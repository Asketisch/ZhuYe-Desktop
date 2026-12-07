//! 导入会话安全落盘：按源会话 UTC 日期分桶 + `serialize_redacted` 脱敏截断 + 原子替换回滚。

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use zhuye_protocol::{RolloutRecord, ThreadId};
use zhuye_rollout::index::{find_files_by_name_prefix, find_session_path, rename_session};
use zhuye_rollout::path::session_path_at;
use zhuye_rollout::redact::serialize_redacted;

use crate::domain::session_import::model::{ImportError, ImportedSession};

/// 单条会话成功写入磁盘后的定位信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReport {
    /// 写入的活跃 JSONL 文件路径。
    pub path: PathBuf,
    /// 写入记录条数（含首行 `SessionMeta`）。
    pub records: usize,
}

/// 检查给定 `ThreadId` 是否已在 `$ZHUYE_HOME/sessions` 索引目录中存在。
pub fn session_exists_in_base(base: &Path, id: ThreadId) -> bool {
    if find_session_path(base, id).is_some() {
        return true;
    }
    let id_str = id.to_string();
    let Ok(matches) = find_files_by_name_prefix(base, &id_str) else {
        return false;
    };
    matches.iter().any(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            n == format!("{id_str}.jsonl") || rotation_stem(p) == Some(id_str.as_str())
        })
    })
}

/// 将 `RolloutRecord` 列表写入 `$ZHUYE_HOME/sessions/YYYY/MM/DD/<thread_id>.jsonl`。
pub fn write_session(
    base: &Path,
    session: &ImportedSession,
    records: &[RolloutRecord],
    force: bool,
) -> Result<WriteReport, ImportError> {
    if records.is_empty() {
        return Err(ImportError::Other("records 为空，拒绝写入".into()));
    }
    match &records[0] {
        RolloutRecord::SessionMeta { session_id, .. } if *session_id == session.thread_id => {}
        RolloutRecord::SessionMeta { .. } => {
            return Err(ImportError::Other(
                "首行 SessionMeta 与目标会话 ID 不一致".into(),
            ));
        }
        _ => return Err(ImportError::Other("首行必须是 SessionMeta".into())),
    }

    let existing = find_session_path(base, session.thread_id);
    if !force && session_exists_in_base(base, session.thread_id) {
        return Err(ImportError::AlreadyExists(session.thread_id.to_string()));
    }

    let target = match existing {
        Some(p) if rotation_stem(&p).is_some() => p
            .parent()
            .ok_or_else(|| ImportError::Other("会话路径缺少父目录".into()))?
            .join(format!("{}.jsonl", rotation_stem(&p).unwrap_or_default())),
        Some(p) => p,
        None => session_path_at(base, session.thread_id, session.started_at),
    };

    if force && target.exists() && !has_session_id(&target, session.thread_id)? {
        return Err(ImportError::Other(format!(
            "目标文件不属于会话 {}，拒绝覆盖: {}",
            session.thread_id,
            target.display()
        )));
    }

    let old_fragments = if force {
        find_old_fragments(base, &target, session.thread_id)?
    } else {
        Vec::new()
    };

    let parent = target
        .parent()
        .ok_or_else(|| ImportError::Other("目标路径缺少父目录".into()))?;
    std::fs::create_dir_all(parent)?;

    write_atomic(&target, records)?;
    for frag in old_fragments {
        let _ = std::fs::remove_file(frag);
    }

    if let Some(title) = session
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Err(e) = rename_session(base, session.thread_id, title)
    {
        tracing::warn!("写入导入会话标题失败 ({e}): {}", session.thread_id);
    }

    Ok(WriteReport {
        path: target,
        records: records.len(),
    })
}

fn write_atomic(target: &Path, records: &[RolloutRecord]) -> Result<(), ImportError> {
    let mut lines = Vec::with_capacity(records.len());
    for rec in records {
        lines.push(serialize_redacted(rec).map_err(|e| ImportError::Json {
            path: target.display().to_string(),
            detail: format!("记录序列化失败: {e}"),
        })?);
    }
    crate::persistence::write_atomic_with_policy(
        target,
        crate::persistence::SymlinkPolicy::ReplaceLink,
        |file| {
            for line in &lines {
                writeln!(file, "{line}")?;
            }
            Ok(())
        },
    )
    .map_err(ImportError::Io)
}

fn rotation_stem(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    let (stem, suffix) = name.rsplit_once('.')?;
    suffix.parse::<u32>().ok().map(|_| stem)
}

fn has_session_id(path: &Path, id: ThreadId) -> Result<bool, ImportError> {
    let file = std::fs::File::open(path)?;
    let mut first = String::new();
    std::io::BufReader::new(file).read_line(&mut first)?;
    Ok(matches!(
        serde_json::from_str::<RolloutRecord>(&first),
        Ok(RolloutRecord::SessionMeta { session_id, .. }) if session_id == id
    ))
}

fn find_old_fragments(
    base: &Path,
    target: &Path,
    id: ThreadId,
) -> Result<Vec<PathBuf>, ImportError> {
    let id_str = id.to_string();
    let target_stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&id_str);
    let mut candidates = std::collections::BTreeSet::new();
    for prefix in [id_str.as_str(), target_stem] {
        candidates.extend(find_files_by_name_prefix(base, prefix)?);
    }
    let mut old = Vec::new();
    for path in candidates {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let relevant = [id_str.as_str(), target_stem]
            .iter()
            .any(|p| stem == *p || rotation_stem(&path) == Some(*p));
        if path == target || !relevant {
            continue;
        }
        if has_session_id(&path, id)? {
            old.push(path);
        } else {
            return Err(ImportError::Other(format!(
                "无法确认旧分片归属，拒绝删除: {}",
                path.display()
            )));
        }
    }
    Ok(old)
}
