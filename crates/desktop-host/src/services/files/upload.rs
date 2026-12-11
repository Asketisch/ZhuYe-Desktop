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
    if bytes.len() > INGEST_MAX {
        return Err(HostError {
            msg: format!("upload too large: {} bytes (max {INGEST_MAX})", bytes.len()),
        });
    }
    let dir: PathBuf = zhuye_config::paths::project_data_path(&agent.workspace(), &["uploads"]);
    std::fs::create_dir_all(&dir).map_err(HostError::from)?;
    let name = format!(
        "{}_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        sanitize_filename(filename)
    );
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(HostError::from)?;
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
