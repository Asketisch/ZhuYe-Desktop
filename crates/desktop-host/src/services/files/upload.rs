//! 上传附件落盘服务 —— 字节或 base64 落盘到 `<workspace>/.zhuye/uploads/`。

use std::path::PathBuf;

use serde::Serialize;

use crate::error::{HostError, HostResult};
use crate::services::agent::base64_decode;
use crate::state::MinimalAgent;

/// 落盘后的绝对路径与字节数。
#[derive(Debug, Clone, Serialize)]
pub struct IngestUploadResult {
    pub path: String,
    pub size: u64,
}

const INGEST_MAX: usize = 64 * 1_048_576;
const MAX_UPLOAD_FILENAME_CHARS: usize = 128;

fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.')
        .to_string();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(MAX_UPLOAD_FILENAME_CHARS)
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "upload.bin".to_string()
    } else {
        cleaned
    }
}

/// 将原始字节直接落盘到工作区 `.zhuye/uploads/` 目录（供原生 GPUI 视图直调）。
pub fn ingest_upload_bytes(
    agent: &MinimalAgent,
    filename: &str,
    bytes: &[u8],
) -> HostResult<IngestUploadResult> {
    if agent.is_unassigned_workspace() {
        return Err(HostError {
            msg: "当前未打开工作区，拒绝保存上传文件".into(),
        });
    }
    if bytes.len() > INGEST_MAX {
        return Err(HostError {
            msg: format!("upload too large: {} bytes (max {INGEST_MAX})", bytes.len()),
        });
    }
    let ws = agent.workspace();
    let dot_dir = zhuye_config::paths::project_data_path(&ws, &[]);
    if std::fs::symlink_metadata(&dot_dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(HostError {
            msg: "拒绝经符号链接 .zhuye 目录写入上传文件".into(),
        });
    }
    let dir: PathBuf = zhuye_config::paths::project_data_path(&ws, &["uploads"]);
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(HostError {
            msg: "拒绝经符号链接 uploads 目录写入上传文件".into(),
        });
    }
    std::fs::create_dir_all(&dir).map_err(HostError::from)?;
    let canon_ws = ws.canonicalize().map_err(HostError::from)?;
    let canon_dir = dir.canonicalize().map_err(HostError::from)?;
    if !canon_dir.starts_with(&canon_ws) {
        return Err(HostError {
            msg: "上传目录越出工作区边界（已拒绝）".into(),
        });
    }
    let name = format!(
        "{}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        sanitize_filename(filename)
    );
    let path = canon_dir.join(name);
    crate::persistence::write_atomic_with_policy(
        &path,
        crate::persistence::SymlinkPolicy::RejectLink,
        |f| {
            use std::io::Write;
            f.write_all(bytes)
        },
    )
    .map_err(HostError::from)?;
    Ok(IngestUploadResult {
        path: path.display().to_string(),
        size: bytes.len() as u64,
    })
}

/// 将 base64 编码的附件字节落盘到工作区 `.zhuye/uploads/` 目录。
pub fn ingest_upload(
    agent: &MinimalAgent,
    filename: &str,
    base64: &str,
) -> HostResult<IngestUploadResult> {
    let bytes = base64_decode(base64).ok_or_else(|| HostError {
        msg: "invalid base64 payload".into(),
    })?;
    ingest_upload_bytes(agent, filename, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_paths_and_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("a/b\\c.txt"), "c.txt");
        assert_eq!(sanitize_filename("报告:final?.pdf"), "报告_final_.pdf");
        assert_eq!(sanitize_filename("..."), "upload.bin");
        assert_eq!(sanitize_filename("/"), "upload.bin");
    }
}
