//! 下载服务辅助函数：Content-Range 解析、HTML 探针、`.part` 路径与 SHA-256 流式计算。

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub(super) async fn sha256_file_async(path: &Path) -> Result<String, String> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || sha256_file(&owned))
        .await
        .map_err(|e| format!("计算 SHA-256 任务异常: {e}"))?
}

/// 解析 HTTP `Content-Range: bytes <start>-<end>/<total|*>` 响应头，返回 `(start, total)`。
pub(crate) fn parse_content_range(raw: &str) -> Option<(u64, Option<u64>)> {
    let trimmed = raw.trim();
    let (unit, rest) = trimmed.split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (range_part, total_part) = rest.trim().split_once('/')?;
    let (start_s, end_s) = range_part.trim().split_once('-')?;
    let start: u64 = start_s.parse().ok()?;
    let end: u64 = end_s.parse().ok()?;
    if end < start {
        return None;
    }
    let total = match total_part.trim() {
        "*" => None,
        t => {
            let n: u64 = t.parse().ok()?;
            if n <= end {
                return None;
            }
            Some(n)
        }
    };
    Some((start, total))
}

pub(super) fn expects_binary_archive(part_path: &Path) -> bool {
    let lower = part_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let name = lower.strip_suffix(".part").unwrap_or(&lower);
    [".tar.gz", ".tgz", ".tar.xz", ".tar.bz2", ".zip", ".gguf"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

pub(super) fn looks_like_html_payload(bytes: &[u8]) -> bool {
    let probe_len = bytes.len().min(64);
    let prefix = String::from_utf8_lossy(&bytes[..probe_len]);
    let trimmed = prefix.trim_start().to_ascii_lowercase();
    trimmed.starts_with("<!doctype") || trimmed.starts_with("<html")
}

pub(crate) fn part_file_path(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download.bin");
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

/// 归档成员单文件解压上限（256 MiB，防压缩炸弹）。
pub(super) const MAX_ARCHIVE_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 归档总解压体积上限（1 GiB，防压缩炸弹）。
pub(super) const MAX_ARCHIVE_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

pub(super) fn is_unzip_member_mode(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 10
        && matches!(bytes[0], b'-' | b'd' | b'l' | b'b' | b'c' | b'p' | b's')
        && bytes[1..].iter().all(|b| {
            matches!(
                b,
                b'r' | b'w' | b'x' | b'-' | b's' | b'S' | b't' | b'T' | b'?'
            )
        })
}

pub(super) fn enforce_unzip_size_limits(verbose_stdout: &[u8]) -> Result<(), String> {
    let mut total: u64 = 0;
    for line in String::from_utf8_lossy(verbose_stdout).lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // 修复原因/依据：仅解析以 Unix 权限列开头的成员行，避免把 “Zip file size: N bytes” 摘要行误算成成员体积。
        if fields.len() >= 4
            && is_unzip_member_mode(fields[0])
            && let Ok(sz) = fields[3].parse::<u64>()
        {
            if sz > MAX_ARCHIVE_FILE_BYTES {
                return Err(format!(
                    "zip 归档单文件超出解压上限（{sz} > {MAX_ARCHIVE_FILE_BYTES} 字节）"
                ));
            }
            total = total.saturating_add(sz);
            if total > MAX_ARCHIVE_TOTAL_BYTES {
                return Err(format!(
                    "zip 归档总解压体积超出上限（{total} > {MAX_ARCHIVE_TOTAL_BYTES} 字节）"
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn enforce_dir_total_size(root: &Path, max_total: u64) -> Result<(), String> {
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(item.path());
            } else {
                if meta.len() > MAX_ARCHIVE_FILE_BYTES {
                    return Err(format!(
                        "解压文件超出体积上限（{} > {MAX_ARCHIVE_FILE_BYTES} 字节）",
                        item.path().display()
                    ));
                }
                total = total.saturating_add(meta.len());
                if total > max_total {
                    return Err(format!(
                        "解压目录总体积超出上限（{total} > {max_total} 字节）"
                    ));
                }
            }
        }
    }
    Ok(())
}
