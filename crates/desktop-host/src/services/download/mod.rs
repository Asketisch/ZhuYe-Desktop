//! 通用多路镜像故障转移、HTTP Range 断点续传、SHA-256 校验与安全解压服务（UI 无关）。

mod archive;
mod helpers;

pub use archive::{
    extract_tar_archive_safely, extract_zip_archive_safely, has_unsafe_path_component,
    is_safe_symlink_target,
};
pub use helpers::sha256_file;
use helpers::{expects_binary_archive, looks_like_html_payload, sha256_file_async};
pub(crate) use helpers::{parse_content_range, part_file_path};

use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use parking_lot::RwLock;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, CONTENT_TYPE, RANGE};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, GITHUB_PROXY_ENV, MirrorCandidate,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const METADATA_TIMEOUT: Duration = Duration::from_secs(20);
const CHUNK_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// 单文件下载硬上限（512 MiB，覆盖最大 362 MiB 端侧模型并防止异常源打爆磁盘）。
pub const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// 下载阶段增量进度回报。
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    /// 当前百分比（`0..=100`，长下载阶段可按调用方区间映射）。
    pub pct: u8,
    /// 当前累计已写入字节数。
    pub downloaded_bytes: u64,
    /// 预期或响应头给出的总字节数。
    pub total_bytes: Option<u64>,
    /// 当前活跃镜像源名称。
    pub mirror: String,
    /// 当前估算下载速率（KiB/s）。
    pub speed_kbps: u64,
}

/// 构建带连接超时的下载客户端。
pub fn build_download_client() -> Result<reqwest::Client, String> {
    Ok(crate::http_client::download().clone())
}

fn global_accel_slot() -> &'static RwLock<DownloadAccelerationOptions> {
    static SLOT: OnceLock<RwLock<DownloadAccelerationOptions>> = OnceLock::new();
    SLOT.get_or_init(|| RwLock::new(DownloadAccelerationOptions::default()))
}

/// 读取当前进程级下载加速配置（默认 `AutoFailover`：`gh-proxy.com` 优先 + 直连回退；未显式设自定义镜像时尊重 `ZHUYE_GITHUB_PROXY`）。
pub fn global_accel_options() -> DownloadAccelerationOptions {
    let mut opts = global_accel_slot().read().clone();
    if opts
        .custom_mirror
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
        && let Ok(env_proxy) = std::env::var(GITHUB_PROXY_ENV)
    {
        let trimmed = env_proxy.trim();
        if !trimmed.is_empty() {
            opts.custom_mirror = Some(trimmed.to_string());
        }
    }
    opts
}

/// 更新进程级全局下载加速配置（由 GPUI 偏好加载与 UI 策略切换同步写入）。
pub fn set_global_accel_options(opts: DownloadAccelerationOptions) {
    *global_accel_slot().write() = opts;
}

/// 沿候选源顺序拉取小体积文本/清单（带尺寸上限保护），返回 `(正文, 命中的源名)`。
pub async fn fetch_text_with_failover(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
    max_bytes: usize,
) -> Result<(String, String), String> {
    let (bytes, label) = fetch_bytes_with_failover(client, candidates, max_bytes).await?;
    let text = String::from_utf8(bytes).map_err(|e| format!("响应不是有效 UTF-8 文本: {e}"))?;
    Ok((text, label))
}

/// 沿候选源顺序拉取有界二进制载荷，返回 `(字节切片, 命中的源名)`。
pub async fn fetch_bytes_with_failover(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
    max_bytes: usize,
) -> Result<(Vec<u8>, String), String> {
    if candidates.is_empty() {
        return Err("没有配置任何可用候选下载地址".to_string());
    }
    let mut errors = Vec::new();
    for cand in candidates {
        match fetch_one_bounded(client, cand, max_bytes).await {
            Ok(bytes) => return Ok((bytes, cand.label.clone())),
            Err(err) => errors.push(format!("{} -> {err}", cand.label)),
        }
    }
    Err(format!("所有候选源均不可达：{}", errors.join("；")))
}

async fn fetch_one_bounded(
    client: &reqwest::Client,
    cand: &MirrorCandidate,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut resp = tokio::time::timeout(METADATA_TIMEOUT, client.get(&cand.url).send())
        .await
        .map_err(|_| "请求超时".to_string())?
        .map_err(|e| format!("连接失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = tokio::time::timeout(CHUNK_READ_TIMEOUT, resp.chunk())
        .await
        .map_err(|_| "读取响应流超时".to_string())?
        .map_err(|e| format!("读取响应失败: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("响应体积超过上限 ({max_bytes} 字节)"));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// 多路故障转移下载文件（仅在提供 `expected_sha256` 时启用 `.part` Range 断点续传与核验）。
/// `pct_cap` 为下载阶段占比上限（默认 `85`，留出后续核验/解压进度空间；传 `100` 表示仅下载）。
#[allow(clippy::too_many_arguments)]
pub async fn download_verified_file(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
    dest_file: &Path,
    expected_sha256: Option<&str>,
    expected_size_bytes: Option<u64>,
    pct_cap: u8,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(String, String), String> {
    if candidates.is_empty() {
        return Err("没有配置任何下载地址".to_string());
    }
    if expected_size_bytes.is_some_and(|sz| sz > MAX_DOWNLOAD_BYTES) {
        return Err(format!(
            "预期文件体积超出硬上限 ({MAX_DOWNLOAD_BYTES} 字节)"
        ));
    }
    if let Some(parent) = dest_file.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("创建目标目录失败: {e}"))?;
    }
    let cap = pct_cap.clamp(10, 100) as u64;
    let part_path = part_file_path(dest_file);
    if let Some(expected) = expected_sha256 {
        if let Ok(meta) = tokio::fs::metadata(&part_path).await
            && meta.is_file()
            && meta.len() <= MAX_DOWNLOAD_BYTES
            && expected_size_bytes.is_none_or(|sz| meta.len() == sz)
            && let Ok(digest) = sha256_file_async(&part_path).await
            && digest.eq_ignore_ascii_case(expected)
        {
            tokio::fs::rename(&part_path, dest_file)
                .await
                .map_err(|e| format!("移动已校验文件失败: {e}"))?;
            return Ok(("本地续传缓存".to_string(), digest));
        }
    } else {
        // 修复原因/依据：无 SHA-256 预期值时禁止复用历史 .part，避免跨次/跨镜像拼接损坏或被投毒文件。
        let _ = tokio::fs::remove_file(&part_path).await;
    }

    let mut errors = Vec::new();
    for cand in candidates {
        match try_download_from_candidate(
            client,
            cand,
            &part_path,
            expected_sha256,
            expected_size_bytes,
            cap,
            progress_tx,
        )
        .await
        {
            Ok(digest) => {
                tokio::fs::rename(&part_path, dest_file)
                    .await
                    .map_err(|e| format!("提交已下载文件失败: {e}"))?;
                return Ok((cand.label.clone(), digest));
            }
            Err(err) => {
                if expected_sha256.is_none() {
                    let _ = tokio::fs::remove_file(&part_path).await;
                }
                errors.push(format!("{} -> {err}", cand.label));
            }
        }
    }
    Err(format!("所有下载源均失败：{}", errors.join("；")))
}

async fn try_download_from_candidate(
    client: &reqwest::Client,
    cand: &MirrorCandidate,
    part_path: &Path,
    expected_sha256: Option<&str>,
    expected_size_bytes: Option<u64>,
    pct_cap: u64,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<String, String> {
    let mut resume_offset = if expected_sha256.is_some() {
        existing_part_offset(part_path, expected_size_bytes).await
    } else {
        let _ = tokio::fs::remove_file(part_path).await;
        0
    };
    let mut req = client.get(&cand.url);
    if resume_offset > 0 {
        req = req.header(RANGE, format!("bytes={resume_offset}-"));
    }

    let mut resp = tokio::time::timeout(CONNECT_TIMEOUT, req.send())
        .await
        .map_err(|_| "建连超时".to_string())?
        .map_err(|e| format!("请求失败: {e}"))?;

    if resp.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        if let Some(exp) = expected_sha256
            && let Ok(d) = sha256_file_async(part_path).await
            && d.eq_ignore_ascii_case(exp)
        {
            return Ok(d);
        }
        let _ = tokio::fs::remove_file(part_path).await;
        resume_offset = 0;
        resp = tokio::time::timeout(CONNECT_TIMEOUT, client.get(&cand.url).send())
            .await
            .map_err(|_| "重试超时".to_string())?
            .map_err(|e| format!("重试失败: {e}"))?;
    }

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let expect_binary = expected_sha256.is_none() && expects_binary_archive(part_path);
    if expect_binary
        && resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| {
                let lower = ct.to_ascii_lowercase();
                lower.contains("text/html") || lower.contains("application/xhtml+xml")
            })
    {
        return Err("镜像返回 HTML 页面而非二进制归档".to_string());
    }

    let (file, mut downloaded, total_size, is_fresh) = if status == StatusCode::PARTIAL_CONTENT
        && resume_offset > 0
        && expected_sha256.is_some()
    {
        let cr_header = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok());
        let Some((start, cr_total)) = cr_header.and_then(parse_content_range) else {
            let _ = tokio::fs::remove_file(part_path).await;
            return Err("206 响应缺少或包含非法的 Content-Range 头".to_string());
        };
        // 修复原因/依据：强制校验 Content-Range 起始偏移与本地已下载字节一致，防止服务端回传错误偏移拼接损坏文件。
        if start != resume_offset {
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(format!(
                "Content-Range 起始偏移不匹配（实际 {start} != 预期 {resume_offset}）"
            ));
        }
        let total = cr_total
            .or_else(|| {
                resp.content_length()
                    .map(|len| resume_offset.saturating_add(len))
            })
            .or(expected_size_bytes);
        if total.is_some_and(|t| t > MAX_DOWNLOAD_BYTES) {
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(format!("文件体积超出硬上限 ({MAX_DOWNLOAD_BYTES} 字节)"));
        }
        let f = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(part_path)
            .await
            .map_err(|e| format!("打开续传文件失败: {e}"))?;
        (f, resume_offset, total, false)
    } else {
        let total = resp.content_length().or(expected_size_bytes);
        if total.is_some_and(|t| t > MAX_DOWNLOAD_BYTES) {
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(format!("文件体积超出硬上限 ({MAX_DOWNLOAD_BYTES} 字节)"));
        }
        let f = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(part_path)
            .await
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        (f, 0u64, total, true)
    };
    let mut writer = tokio::io::BufWriter::with_capacity(128 * 1024, file);
    let mut inline_hasher = is_fresh.then(Sha256::new);
    let max_allowed =
        expected_size_bytes.map_or(MAX_DOWNLOAD_BYTES, |sz| sz.min(MAX_DOWNLOAD_BYTES));

    let mut last_pct = total_size
        .filter(|&t| t > 0)
        .map_or(2, |t| ((downloaded * pct_cap) / t).clamp(2, pct_cap) as u8);
    let mut win_start = Instant::now();
    let mut win_bytes = 0u64;
    let mut last_speed_kbps = 0u64;
    let mut stream = resp.bytes_stream();
    let mut first_chunk_checked = !is_fresh || !expect_binary;

    loop {
        let next_chunk = tokio::time::timeout(CHUNK_READ_TIMEOUT, stream.next())
            .await
            .map_err(|_| "读取字节流超时（已停滞超过 30 秒）".to_string())?;
        let Some(chunk) = next_chunk else { break };
        let bytes = chunk.map_err(|e| format!("下载流中断: {e}"))?;
        if !first_chunk_checked && !bytes.is_empty() {
            first_chunk_checked = true;
            if looks_like_html_payload(&bytes) {
                drop(writer);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err("镜像返回 HTML 网页而非预期载荷".to_string());
            }
        }
        let next_total = downloaded
            .checked_add(bytes.len() as u64)
            .filter(|&n| n <= max_allowed);
        let Some(next_downloaded) = next_total else {
            drop(writer);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(format!("下载体积超出允许上限 ({max_allowed} 字节)"));
        };
        writer
            .write_all(&bytes)
            .await
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        if let Some(h) = inline_hasher.as_mut() {
            h.update(&bytes);
        }
        downloaded = next_downloaded;
        win_bytes = win_bytes.saturating_add(bytes.len() as u64);

        let elapsed = win_start.elapsed();
        if elapsed >= Duration::from_millis(450) {
            let secs = elapsed.as_secs_f64().max(0.001);
            last_speed_kbps = ((win_bytes as f64 / 1024.0) / secs) as u64;
            win_start = Instant::now();
            win_bytes = 0;
        }
        if let Some(tx) = progress_tx {
            let pct = total_size.filter(|&t| t > 0).map_or(last_pct, |t| {
                ((downloaded * pct_cap) / t).clamp(2, pct_cap) as u8
            });
            if pct >= last_pct + 2 || (elapsed >= Duration::from_millis(700) && last_speed_kbps > 0)
            {
                last_pct = pct;
                let _ = tx.send(DownloadProgress {
                    pct,
                    downloaded_bytes: downloaded,
                    total_bytes: total_size,
                    mirror: cand.label.clone(),
                    speed_kbps: last_speed_kbps,
                });
            }
        }
    }

    writer.flush().await.map_err(|e| format!("落盘失败: {e}"))?;
    drop(writer);

    let actual_digest = match inline_hasher {
        Some(hasher) => hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        None => sha256_file_async(part_path).await?,
    };
    if let Some(expected) = expected_sha256
        && !actual_digest.eq_ignore_ascii_case(expected)
    {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(format!("SHA-256 不匹配 ({actual_digest} != {expected})"));
    }
    Ok(actual_digest)
}

async fn existing_part_offset(part_path: &Path, expected_size_bytes: Option<u64>) -> u64 {
    let Ok(meta) = tokio::fs::metadata(part_path).await else {
        return 0;
    };
    let len = meta.len();
    let cap = expected_size_bytes.map_or(MAX_DOWNLOAD_BYTES, |e| e.min(MAX_DOWNLOAD_BYTES));
    if len >= cap {
        let _ = tokio::fs::remove_file(part_path).await;
        return 0;
    }
    len
}

#[cfg(test)]
mod tests;
