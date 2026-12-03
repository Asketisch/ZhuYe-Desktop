//! 会话导出服务（Markdown 与公共原子写盘封装）。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_protocol::ThreadId;

use crate::error::{HostError, HostResult};
use crate::session_replay::replay_for_export;

/// Markdown 导出结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkdownExportResult {
    pub path: String,
    pub bytes: u64,
}

/// 导出文件的落点（`~/.zhuye/exports/`）。JSON 与 Markdown 导出共用。
pub fn exports_dir() -> HostResult<PathBuf> {
    let dir = zhuye_config::paths::data_path(&["exports"]).ok_or_else(|| HostError {
        msg: "no HOME dir for exports".into(),
    })?;
    std::fs::create_dir_all(&dir).map_err(HostError::from)?;
    Ok(dir)
}

/// 回放 session 并导出成 Markdown 转写稿，写入 `~/.zhuye/exports/<id>.md`。
pub async fn export_session_markdown(id: ThreadId) -> HostResult<MarkdownExportResult> {
    let records = replay_for_export(&id).await.map_err(HostError::from)?;

    let mut out = zhuye_rollout::export::render_transcript(&id, &records);
    let stats = zhuye_rollout::index::session_stats(&zhuye_rollout::path::default_base(), id);
    out.push_str(&zhuye_rollout::export::render_usage_section(stats.as_ref()));

    let export_dir = exports_dir()?;
    let dest = export_dir.join(format!("{id}.md"));
    write_export(&dest, |file| {
        std::io::Write::write_all(file, out.as_bytes())
    })
    .map_err(HostError::from)?;
    Ok(MarkdownExportResult {
        path: dest.to_string_lossy().into_owned(),
        bytes: out.len() as u64,
    })
}

/// 原子写导出文件（临时文件 + `sync_all` + `persist` 替换符号链接而不写穿目标）。
pub fn write_export(
    path: &std::path::Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "export path has no parent",
        )
    })?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_export_preserves_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.md");
        std::fs::write(&path, "original").unwrap();
        assert!(
            write_export(&path, |file| {
                std::io::Write::write_all(file, b"partial")?;
                Err(std::io::Error::other("simulated write failure"))
            })
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn export_replaces_a_symlink_without_modifying_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        let path = dir.path().join("session.md");
        std::fs::write(&original, "keep me").unwrap();
        std::os::unix::fs::symlink(&original, &path).unwrap();
        write_export(&path, |file| std::io::Write::write_all(file, b"export")).unwrap();
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "keep me");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "export");
        assert!(
            !std::fs::symlink_metadata(path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn upstream_renderers_produce_transcript_and_usage() {
        let id = ThreadId::new();
        let record = zhuye_protocol::RolloutRecord::Message {
            turn_id: zhuye_protocol::TurnId::new(),
            role: zhuye_protocol::MessageRole::User,
            content: serde_json::Value::String("hello".into()),
        };
        let md = zhuye_rollout::export::render_transcript(&id, &[record]);
        assert!(md.contains("## Turn 1"));
        assert!(md.contains("**user**: hello"));
        assert_eq!(
            zhuye_rollout::export::render_usage_section(None),
            String::new()
        );
    }
}
