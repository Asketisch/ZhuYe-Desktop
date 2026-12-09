//! 浏览器运行时多源加速探测、HTTP Range 断点续传与强制 SHA-256 校验引擎。

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::RANGE;
use sha2::{Digest, Sha256};

use crate::domain::browser::runtime_manifest::{BrowserRuntimeManifest, MirrorCandidate};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);
const CHUNK_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// 下载阶段增量进度回报。
#[derive(Debug, Clone)]
pub struct DownloadProgress {
    /// 当前百分比（`2..=85`）。
    pub pct: u8,
    /// 当前活跃镜像源名称。
    pub mirror: String,
    /// 当前估算下载速率（KiB/s）。
    pub speed_kbps: u64,
}

/// 构建带连接超时的下载客户端。
pub fn build_download_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(concat!("ZhuYe-Desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
}

/// 沿候选源顺序拉取并解析 `browser-runtime-manifest.json`。
pub async fn fetch_manifest_with_failover(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
) -> Result<(BrowserRuntimeManifest, String), String> {
    if candidates.is_empty() {
        return Err("没有配置任何可用扩展清单候选地址".to_string());
    }
    let mut errors = Vec::new();
    for cand in candidates {
        match fetch_one_manifest(client, cand).await {
            Ok(m) => return Ok((m, cand.label.clone())),
            Err(err) => errors.push(format!("{} -> {err}", cand.label)),
        }
    }
    Err(format!(
        "所有浏览器运行时清单源均不可达：{}",
        errors.join("；")
    ))
}

async fn fetch_one_manifest(
    client: &reqwest::Client,
    cand: &MirrorCandidate,
) -> Result<BrowserRuntimeManifest, String> {
    let resp = tokio::time::timeout(MANIFEST_TIMEOUT, client.get(&cand.url).send())
        .await
        .map_err(|_| "请求超时".to_string())?
        .map_err(|e| format!("连接失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = tokio::time::timeout(MANIFEST_TIMEOUT, resp.bytes())
        .await
        .map_err(|_| "读取清单响应超时".to_string())?
        .map_err(|e| format!("读取响应失败: {e}"))?;
    let manifest: BrowserRuntimeManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("非有效 JSON 清单: {e}"))?;
    if manifest.schema_version != 1 {
        return Err(format!(
            "不支持的清单 schemaVersion: {}",
            manifest.schema_version
        ));
    }
    Ok(manifest)
}

/// 多路故障转移下载归档（支持 `.part` Range 断点续传与强制 SHA-256 核验）。
pub async fn download_verified_archive(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
    dest_archive: &Path,
    expected_sha256: Option<&str>,
    expected_size_bytes: Option<u64>,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(String, String), String> {
    if candidates.is_empty() {
        return Err("没有配置任何归档下载地址".to_string());
    }
    let part_path = part_file_path(dest_archive);
    if let Some(expected) = expected_sha256
        && part_path.is_file()
        && let Ok(meta) = std::fs::metadata(&part_path)
        && expected_size_bytes.is_none_or(|sz| meta.len() == sz)
        && let Ok(digest) = sha256_file(&part_path)
        && digest.eq_ignore_ascii_case(expected)
    {
        std::fs::rename(&part_path, dest_archive)
            .map_err(|e| format!("移动已校验归档失败: {e}"))?;
        return Ok(("本地续传缓存".to_string(), digest));
    }

    let mut errors = Vec::new();
    for cand in candidates {
        match try_download_from_candidate(
            client,
            cand,
            &part_path,
            expected_sha256,
            expected_size_bytes,
            progress_tx,
        )
        .await
        {
            Ok(digest) => {
                std::fs::rename(&part_path, dest_archive)
                    .map_err(|e| format!("提交已下载归档失败: {e}"))?;
                return Ok((cand.label.clone(), digest));
            }
            Err(err) => {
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
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<String, String> {
    let mut resume_offset = existing_part_offset(part_path, expected_size_bytes);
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
            && let Ok(d) = sha256_file(part_path)
            && d.eq_ignore_ascii_case(exp)
        {
            return Ok(d);
        }
        let _ = std::fs::remove_file(part_path);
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

    let (mut file, mut downloaded, total_size) =
        if status == StatusCode::PARTIAL_CONTENT && resume_offset > 0 {
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .map_err(|e| format!("打开续传文件失败: {e}"))?;
            let total = resp
                .content_length()
                .map(|len| resume_offset.saturating_add(len))
                .or(expected_size_bytes);
            (f, resume_offset, total)
        } else {
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(part_path)
                .map_err(|e| format!("创建临时归档失败: {e}"))?;
            (f, 0u64, resp.content_length().or(expected_size_bytes))
        };

    let mut last_pct = total_size
        .filter(|&t| t > 0)
        .map_or(2, |t| ((downloaded * 85) / t).clamp(2, 85) as u8);
    let mut win_start = Instant::now();
    let mut win_bytes = 0u64;
    let mut last_speed_kbps = 0u64;
    let mut stream = resp.bytes_stream();

    loop {
        let next_chunk = tokio::time::timeout(CHUNK_READ_TIMEOUT, stream.next())
            .await
            .map_err(|_| "读取字节流超时（已停滞超过 30 秒）".to_string())?;
        let Some(chunk) = next_chunk else { break };
        let bytes = chunk.map_err(|e| format!("下载流中断: {e}"))?;
        file.write_all(&bytes)
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);
        win_bytes = win_bytes.saturating_add(bytes.len() as u64);

        let elapsed = win_start.elapsed();
        if elapsed >= Duration::from_millis(450) {
            let secs = elapsed.as_secs_f64().max(0.001);
            last_speed_kbps = ((win_bytes as f64 / 1024.0) / secs) as u64;
            win_start = Instant::now();
            win_bytes = 0;
        }
        if let Some(tx) = progress_tx {
            let pct = total_size
                .filter(|&t| t > 0)
                .map_or(last_pct, |t| ((downloaded * 85) / t).clamp(2, 85) as u8);
            if pct >= last_pct + 2 || (elapsed >= Duration::from_millis(700) && last_speed_kbps > 0)
            {
                last_pct = pct;
                let _ = tx.send(DownloadProgress {
                    pct,
                    mirror: cand.label.clone(),
                    speed_kbps: last_speed_kbps,
                });
            }
        }
    }

    file.flush().map_err(|e| format!("落盘失败: {e}"))?;
    drop(file);

    let actual_digest = sha256_file(part_path)?;
    if let Some(expected) = expected_sha256
        && !actual_digest.eq_ignore_ascii_case(expected)
    {
        // 防代理投毒/截断：校验失败立即删掉临时文件并切换到下一个镜像。
        let _ = std::fs::remove_file(part_path);
        return Err(format!("SHA-256 不匹配 ({actual_digest} != {expected})"));
    }
    Ok(actual_digest)
}

fn existing_part_offset(part_path: &Path, expected_size_bytes: Option<u64>) -> u64 {
    let Ok(meta) = std::fs::metadata(part_path) else {
        return 0;
    };
    let len = meta.len();
    if expected_size_bytes.is_some_and(|exp| len >= exp) {
        let _ = std::fs::remove_file(part_path);
        return 0;
    }
    len
}

fn part_file_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("runtime.tar.xz");
    dest.with_file_name(format!("{name}.part"))
}

/// 对磁盘文件流式计算小写十六进制 SHA-256 摘要。
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("打开文件计算校验和失败: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("读取文件失败: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn hex_sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[tokio::test]
    async fn failover_skips_404_and_corrupt_proxy_then_succeeds() {
        let server = MockServer::start().await;
        let good_payload = b"valid-tar-xz-payload-bytes-0123456789".to_vec();
        let expected = hex_sha256(&good_payload);

        Mock::given(method("GET"))
            .and(path("/mirror1/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/mirror2/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"tampered-bytes".to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/mirror3/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(good_payload.clone()))
            .mount(&server)
            .await;

        let cands = vec![
            MirrorCandidate {
                label: "源1".into(),
                url: format!("{}/mirror1/pkg.tar.xz", server.uri()),
            },
            MirrorCandidate {
                label: "被篡改源".into(),
                url: format!("{}/mirror2/pkg.tar.xz", server.uri()),
            },
            MirrorCandidate {
                label: "直连源".into(),
                url: format!("{}/mirror3/pkg.tar.xz", server.uri()),
            },
        ];

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("pkg.tar.xz");
        let client = build_download_client().unwrap();
        let (used, digest) = download_verified_archive(
            &client,
            &cands,
            &dest,
            Some(&expected),
            Some(good_payload.len() as u64),
            None,
        )
        .await
        .expect("failover should succeed");
        assert_eq!(used, "直连源");
        assert_eq!(digest, expected);
        assert_eq!(std::fs::read(&dest).unwrap(), good_payload);
        assert!(!part_file_path(&dest).exists());
    }

    #[tokio::test]
    async fn resumes_partial_download_with_206_and_verifies_full_sha256() {
        let server = MockServer::start().await;
        let full = b"0123456789abcdef-rest-of-archive".to_vec();
        let split = 10usize;
        let expected = hex_sha256(&full);

        Mock::given(method("GET"))
            .and(path("/archive.tar.xz"))
            .and(header("range", "bytes=10-"))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header(
                        "Content-Range",
                        format!("bytes 10-{}/{}", full.len() - 1, full.len()),
                    )
                    .set_body_bytes(full[split..].to_vec()),
            )
            .mount(&server)
            .await;

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("archive.tar.xz");
        std::fs::write(part_file_path(&dest), &full[..split]).unwrap();

        let cands = vec![MirrorCandidate {
            label: "续传源".into(),
            url: format!("{}/archive.tar.xz", server.uri()),
        }];
        let client = build_download_client().unwrap();
        let (_, digest) = download_verified_archive(
            &client,
            &cands,
            &dest,
            Some(&expected),
            Some(full.len() as u64),
            None,
        )
        .await
        .expect("range resume should verify");
        assert_eq!(digest, expected);
        assert_eq!(std::fs::read(&dest).unwrap(), full);
    }

    #[tokio::test]
    async fn manifest_failover_rejects_html_200_page() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/proxy/manifest.json"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("<html>502 proxy error</html>"),
            )
            .mount(&server)
            .await;
        let valid_json = serde_json::json!({
            "schemaVersion": 1,
            "releaseVersion": "0.1.0",
            "cefVersion": "158.0.7",
            "ipcProtocolVersion": 1,
            "platforms": {}
        });
        Mock::given(method("GET"))
            .and(path("/direct/manifest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(valid_json))
            .mount(&server)
            .await;

        let cands = vec![
            MirrorCandidate {
                label: "代理HTML".into(),
                url: format!("{}/proxy/manifest.json", server.uri()),
            },
            MirrorCandidate {
                label: "直连".into(),
                url: format!("{}/direct/manifest.json", server.uri()),
            },
        ];
        let client = build_download_client().unwrap();
        let (manifest, label) = fetch_manifest_with_failover(&client, &cands).await.unwrap();
        assert_eq!(label, "直连");
        assert_eq!(manifest.release_version, "0.1.0");
    }
}
