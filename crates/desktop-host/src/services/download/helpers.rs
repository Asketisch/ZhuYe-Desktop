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

/// 在调用外部 `tar -xf` 前预检 `tar -tvf` 输出中的成员体积，阻断压缩炸弹先写爆磁盘。
pub(super) fn enforce_tar_verbose_size_limits(verbose_stdout: &[u8]) -> Result<(), String> {
    let mut total: u64 = 0;
    for line in String::from_utf8_lossy(verbose_stdout).lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 5 || !is_unzip_member_mode(fields[0]) {
            continue;
        }
        // GNU tar: `-rw-r--r-- user/group 12345 YYYY-MM-DD HH:MM path`（索引 2 为体积）
        // bsdtar:  `-rw-r--r--  0 user group 12345 Mon DD HH:MM path`（索引 4 为体积）
        let size_opt = if fields[1].contains('/') {
            fields[2].parse::<u64>().ok()
        } else {
            fields[4].parse::<u64>().ok()
        };
        let Some(sz) = size_opt else {
            continue;
        };
        if sz > MAX_ARCHIVE_FILE_BYTES {
            return Err(format!(
                "tar 归档单文件超出解压上限（{sz} > {MAX_ARCHIVE_FILE_BYTES} 字节）"
            ));
        }
        total = total.saturating_add(sz);
        if total > MAX_ARCHIVE_TOTAL_BYTES {
            return Err(format!(
                "tar 归档总解压体积超出上限（{total} > {MAX_ARCHIVE_TOTAL_BYTES} 字节）"
            ));
        }
    }
    Ok(())
}

pub(super) fn clean_relative_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        if let std::path::Component::Normal(s) = c {
            out.push(s);
        }
    }
    out
}

/// 检查成员路径的任一祖先是否命中已登记的符号链接路径集合。
pub(super) fn has_symlink_ancestor(
    rel: &Path,
    seen_symlinks: &std::collections::HashSet<PathBuf>,
) -> bool {
    let mut cur = PathBuf::new();
    let comps: Vec<_> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s),
            _ => None,
        })
        .collect();
    for seg in comps.iter().take(comps.len().saturating_sub(1)) {
        cur.push(seg);
        if seen_symlinks.contains(&cur) {
            return true;
        }
    }
    false
}

/// 检查相对软链接目标在词法路径展开时是否穿越任何先前出现的符号链接，
/// 防止 `s1 -> ../../..` 配合 `s2 -> a/b/c/s1/../../..` 绕过词法深度校验逃逸。
pub(super) fn symlink_target_crosses_symlink(
    member: &Path,
    target: &Path,
    seen_symlinks: &std::collections::HashSet<PathBuf>,
) -> bool {
    if seen_symlinks.is_empty() {
        return false;
    }
    let mut stack: Vec<std::ffi::OsString> = Vec::new();
    if let Some(parent) = member.parent() {
        for c in parent.components() {
            if let std::path::Component::Normal(s) = c {
                stack.push(s.to_os_string());
            }
        }
    }
    let mut crossed_symlink = false;
    for c in target.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                // 回溯时若此前已穿越符号链接或当前指向的完整前缀是先前创建的符号链接，
                // 则 `..` 将按真实目标展开导致深度失真。
                let prefix: PathBuf = stack.iter().collect();
                if crossed_symlink || seen_symlinks.contains(&prefix) {
                    return true;
                }
                stack.pop();
            }
            std::path::Component::Normal(s) => {
                stack.push(s.to_os_string());
                let prefix: PathBuf = stack.iter().collect();
                if seen_symlinks.contains(&prefix) {
                    crossed_symlink = true;
                }
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => return true,
        }
    }
    false
}
