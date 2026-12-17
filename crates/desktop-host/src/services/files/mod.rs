//! 工作区文件树浏览、安全文本读写与附件处理服务。

pub mod image;
pub(crate) mod remote;
pub mod upload;

#[cfg(test)]
mod tests;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

pub use image::{ImageBase64Result, read_image_base64};
pub use upload::{IngestUploadResult, ingest_upload};

/// 返回给调用方的目录条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    /// 取值 `"file" | "dir" | "symlink"`。
    pub kind: String,
    pub size: u64,
    pub mtime: i64,
    pub depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirListing {
    pub root: String,
    pub entries: Vec<DirEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileReadResult {
    pub path: String,
    pub content: String,
    pub size: u64,
    pub binary: bool,
    pub truncated: bool,
}

const FILE_READ_MAX: u64 = 1_048_576; // 1 MiB

/// 列出工作区沙盒内的目录内容。
pub fn list_dir(
    agent: &MinimalAgent,
    path: Option<&str>,
    max_depth: Option<usize>,
) -> HostResult<DirListing> {
    list_dir_at(&agent.workspace(), path, max_depth)
}

/// 按显式工作区根目录列出目录内容（供 P2P 宿主机端在不切换本地前沿工作区的情况下服务同账户节点）。
pub fn list_dir_at(
    workspace: &Path,
    path: Option<&str>,
    max_depth: Option<usize>,
) -> HostResult<DirListing> {
    let requested = path.unwrap_or("");
    let root = resolve_under_workspace(workspace, requested)?;
    if !root.is_dir() {
        return Err(HostError {
            msg: format!("not a directory: {}", root.display()),
        });
    }
    let max_d = max_depth.unwrap_or(4);
    let mut entries: Vec<DirEntry> = Vec::new();
    let mut truncated = false;
    const CAP: usize = 2_000;
    walk_dir(&root, 0, max_d, &mut entries, &mut truncated, CAP);
    Ok(DirListing {
        root: root.display().to_string(),
        entries,
        truncated,
    })
}

/// 异步双模列出工作区目录（前景为远程 SSH 或 Tailscale 会话时透明代理至远端工作目录）。
pub async fn list_dir_async(
    agent: &MinimalAgent,
    path: Option<&str>,
    max_depth: Option<usize>,
) -> HostResult<DirListing> {
    if let Some(target) = crate::state::remote::foreground_remote_target_kind(agent).await {
        return if target.is_tailscale {
            crate::remote_ext::call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                zhuye_remote_ipc::WorkspaceRpcKind::FsList {
                    path: path.map(ToOwned::to_owned),
                    max_depth,
                },
            )
            .await
        } else {
            remote::remote_list_dir(agent, &target.host_key, &target.cwd, path, max_depth).await
        };
    }
    let agent_c = agent.clone();
    let path_owned = path.map(ToOwned::to_owned);
    tokio::task::spawn_blocking(move || list_dir(&agent_c, path_owned.as_deref(), max_depth))
        .await
        .map_err(|e| HostError {
            msg: format!("list_dir task aborted: {e}"),
        })?
}

pub(super) fn walk_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<DirEntry>,
    truncated: &mut bool,
    cap: usize,
) {
    if *truncated {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut sorted: Vec<_> = read.filter_map(|e| e.ok()).collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(depth_first_sort_key(e)));
    for entry in sorted {
        if *truncated {
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if should_skip(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if out.len() >= cap {
            *truncated = true;
            return;
        }
        let path = entry.path();
        // 先用 `file_type()`（不跟随软链）拦截符号链接目录循环与跨界逃逸，仅对常规条目调用 `metadata()`。
        let (kind, size, mtime) = if ft.is_symlink() {
            ("symlink", 0, 0)
        } else {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mt = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            if ft.is_dir() {
                ("dir", 0, mt)
            } else {
                ("file", meta.len(), mt)
            }
        };
        out.push(DirEntry {
            name,
            path: path.display().to_string(),
            kind: kind.to_string(),
            size,
            mtime,
            depth,
        });
        if kind == "dir" && depth + 1 < max_depth {
            walk_dir(&path, depth + 1, max_depth, out, truncated, cap);
        }
    }
}

pub fn depth_first_sort_key(entry: &std::fs::DirEntry) -> (u8, String) {
    let name = entry.file_name().to_string_lossy().to_string();
    let is_dir = entry
        .file_type()
        .map_or(1, |t| if t.is_dir() { 0 } else { 1 });
    (is_dir, name.to_ascii_lowercase())
}

pub fn should_skip(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    matches!(
        name,
        "node_modules" | "target" | "dist" | "build" | "__pycache__" | "venv" | ".next" | ".cache"
    )
}

/// 读取工作区沙盒内的文本文件（超过 1 MiB 截断；二进制拒绝有损解码）。
pub fn read_file(agent: &MinimalAgent, path: &str) -> HostResult<FileReadResult> {
    read_file_at(&agent.workspace(), path)
}

/// 按显式工作区根目录读取工作区沙盒内的文本文件。
pub fn read_file_at(workspace: &Path, path: &str) -> HostResult<FileReadResult> {
    let resolved = resolve_under_workspace(workspace, path)?;
    let mut f = std::fs::File::open(&resolved).map_err(HostError::from)?;
    let meta = f.metadata().map_err(HostError::from)?;
    if !meta.is_file() {
        return Err(HostError {
            msg: format!("not a file: {}", resolved.display()),
        });
    }
    let (bytes, mut truncated, mut size) = read_file_preview(&mut f, meta.len())?;
    let final_size = f.metadata()?.len();
    truncated |= final_size > bytes.len() as u64;
    size = size.max(final_size);

    let (content, binary) = decode_file_content(&bytes, truncated);
    Ok(FileReadResult {
        path: resolved.display().to_string(),
        content,
        size,
        binary,
        truncated,
    })
}

/// 异步双模读取工作区文件（前景远程时自动经 SSH 或 Tailscale 读取并校验路径边界）。
pub async fn read_file_async(agent: &MinimalAgent, path: &str) -> HostResult<FileReadResult> {
    if let Some(target) = crate::state::remote::foreground_remote_target_kind(agent).await {
        return if target.is_tailscale {
            crate::remote_ext::call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                zhuye_remote_ipc::WorkspaceRpcKind::FsRead {
                    path: path.to_string(),
                },
            )
            .await
        } else {
            remote::remote_read_file(agent, &target.host_key, &target.cwd, path).await
        };
    }
    let agent_c = agent.clone();
    let path_owned = path.to_string();
    tokio::task::spawn_blocking(move || read_file(&agent_c, &path_owned))
        .await
        .map_err(|e| HostError {
            msg: format!("read_file task aborted: {e}"),
        })?
}

pub(super) fn read_file_preview(
    reader: &mut impl Read,
    initial_size: u64,
) -> std::io::Result<(Vec<u8>, bool, u64)> {
    let mut bytes = Vec::new();
    reader.take(FILE_READ_MAX + 1).read_to_end(&mut bytes)?;
    let observed_size = bytes.len() as u64;
    let truncated = initial_size > FILE_READ_MAX || observed_size > FILE_READ_MAX;
    bytes.truncate(FILE_READ_MAX as usize);
    Ok((bytes, truncated, initial_size.max(observed_size)))
}

pub(crate) fn decode_file_content(bytes: &[u8], truncated: bool) -> (String, bool) {
    if bytes.contains(&0) {
        return (String::new(), true);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), false),
        Err(error) if truncated && error.error_len().is_none() => (
            String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned(),
            false,
        ),
        Err(_) => (String::new(), true),
    }
}

/// 原子写回工作区沙盒内的文本文件（编辑器保存 / Reject 还原）。
pub fn write_file(agent: &MinimalAgent, path: &str, content: &str) -> HostResult<String> {
    write_file_at(&agent.workspace(), path, content)
}

/// 按显式工作区根目录原子写回沙盒内的文本文件。
pub fn write_file_at(workspace: &Path, path: &str, content: &str) -> HostResult<String> {
    let resolved = resolve_under_workspace(workspace, path)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent).map_err(HostError::from)?;
    }
    atomic_write(&resolved, content.as_bytes()).map_err(HostError::from)?;
    tracing::info!(path = %resolved.display(), bytes = content.len(), "file written");
    Ok(resolved.display().to_string())
}

/// 异步双模原子写回工作区文本文件（前景远程时经 SSH 或 Tailscale 安全写回）。
pub async fn write_file_async(
    agent: &MinimalAgent,
    path: &str,
    content: &str,
) -> HostResult<String> {
    if let Some(target) = crate::state::remote::foreground_remote_target_kind(agent).await {
        return if target.is_tailscale {
            crate::remote_ext::call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                zhuye_remote_ipc::WorkspaceRpcKind::FsWrite {
                    path: path.to_string(),
                    content: content.to_string(),
                },
            )
            .await
        } else {
            remote::remote_write_file(agent, &target.host_key, &target.cwd, path, content).await
        };
    }
    let agent_c = agent.clone();
    let path_owned = path.to_string();
    let body_owned = content.to_string();
    tokio::task::spawn_blocking(move || write_file(&agent_c, &path_owned, &body_owned))
        .await
        .map_err(|e| HostError {
            msg: format!("write_file task aborted: {e}"),
        })?
}

pub(super) fn atomic_write(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_name()
        .map_or_else(|| "file".to_string(), |n| n.to_string_lossy().into_owned());
    let temp = parent.join(format!(".{stem}.{}.tmp", uuid::Uuid::new_v4()));
    let existing = std::fs::metadata(path).ok();
    if let Some(meta) = &existing
        && meta.permissions().readonly()
    {
        let _ = std::fs::remove_file(&temp);
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("file is read-only: {}", path.display()),
        ));
    }
    let preserve = existing.map(|m| m.permissions());
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(content)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        if let Some(permissions) = preserve {
            std::fs::set_permissions(&temp, permissions)?;
        }
        rename_replace(&temp, path)?;
        Ok(())
    })();
    if write.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    write
}

#[cfg(windows)]
fn rename_replace(temp: &Path, path: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..10 {
        match std::fs::rename(temp, path) {
            Ok(()) => return Ok(()),
            Err(error) if error.raw_os_error() == Some(5) => {
                last = Some(error);
                if attempt < 9 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("rename failed without error")))
}

#[cfg(not(windows))]
fn rename_replace(temp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(temp, path)
}

/// 确保 `path` 解析后位于已配置的工作区之内，防止 `..` 与悬空符号链接逃逸。
pub fn resolve_under_workspace(workspace: &Path, path: &str) -> HostResult<PathBuf> {
    let p = Path::new(path);
    if p.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(HostError {
            msg: format!("path must not contain '..': {path}"),
        });
    }
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace.join(p)
    };
    let canon_workspace = std::fs::canonicalize(workspace).map_err(HostError::from)?;
    let mut canon_joined = None;
    for ancestor in joined.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => {
                let canon = std::fs::canonicalize(ancestor).map_err(HostError::from)?;
                let suffix = joined.strip_prefix(ancestor).map_err(|e| HostError {
                    msg: format!("invalid path: {e}"),
                })?;
                canon_joined = Some(if suffix.as_os_str().is_empty() {
                    canon
                } else {
                    canon.join(suffix)
                });
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(HostError::from(e)),
        }
    }
    let canon_joined = canon_joined.ok_or_else(|| HostError {
        msg: format!("cannot resolve path: {}", joined.display()),
    })?;
    if !canon_joined.starts_with(&canon_workspace) {
        return Err(HostError {
            msg: format!(
                "path escapes workspace: {} (workspace={})",
                canon_joined.display(),
                canon_workspace.display()
            ),
        });
    }
    Ok(canon_joined)
}
