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
