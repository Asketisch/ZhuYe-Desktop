//! 会话回放与文件定位共享实现（UI 无关）。
//!
//! 作为全树 JSONL 扫描与回放的唯一事实源，供 `state/reload.rs`、
//! 宿主会话服务及纯 Rust GPUI 前端共用。

use std::path::{Path, PathBuf};

use zhuye_llm::ChatMessage;
use zhuye_protocol::{RolloutRecord, ThreadId};
use zhuye_rollout::reader as rollout_reader;

/// 复用 `zhuye_rollout::path::default_base()` = `$HOME/.zhuye/sessions`。
pub fn sessions_base() -> Option<PathBuf> {
    Some(zhuye_rollout::path::default_base())
}

/// 回放一个 session 的全部记录。
///
/// 全树扫描该 session 的全部 JSONL 文件（活跃文件 + 轮转副本 + 历史日期目录），
/// 按时间序拼接回放。
pub async fn replay_session(base: &Path, id: &ThreadId) -> anyhow::Result<Vec<RolloutRecord>> {
    let mut records = Vec::new();
    for path in session_files(base, id)? {
        records.extend(rollout_reader::replay_path(&path).await?);
    }
    Ok(records)
}

/// coding plan 热重载路径复用：replay 全量历史 → `records_to_preload`。
pub async fn replay_for_preload(id: &ThreadId) -> anyhow::Result<Vec<ChatMessage>> {
    let base = sessions_base().ok_or_else(|| anyhow::anyhow!("no HOME dir for sessions"))?;
    let records = replay_session(&base, id).await?;
    Ok(zhuye_core::resume::records_to_preload(&records))
}

/// 导出路径（JSON / Markdown）共用的回放入口。
pub async fn replay_for_export(id: &ThreadId) -> anyhow::Result<Vec<RolloutRecord>> {
    let base = sessions_base().ok_or_else(|| anyhow::anyhow!("no HOME dir for sessions"))?;
    replay_session(&base, id).await
}

/// 收集会话记录并按日期、轮转序号倒序排列（活跃文件最后）。
pub fn session_files(base: &Path, id: &ThreadId) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    match std::fs::read_dir(base) {
        Ok(entries) => collect_session_files(entries, id, &mut out)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    }
    out.sort_by(|a, b| sort_session_paths(a, b));
    Ok(out)
}

fn sort_session_paths(a: &Path, b: &Path) -> std::cmp::Ordering {
    let rank = |path: &Path| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.rsplit_once('.'))
            .and_then(|(_, suffix)| suffix.parse::<usize>().ok())
            .unwrap_or(0)
    };
    a.parent()
        .cmp(&b.parent())
        .then_with(|| rank(b).cmp(&rank(a)))
        .then_with(|| a.cmp(b))
}

/// 单次遍历会话树批量收集多个会话的文件列表，消除调用方逐会话全树扫盘（O(N×M) → O(M)）。
pub fn session_files_map(
    base: &Path,
    ids: &std::collections::HashSet<ThreadId>,
) -> std::io::Result<std::collections::HashMap<ThreadId, Vec<PathBuf>>> {
    let mut map: std::collections::HashMap<ThreadId, Vec<PathBuf>> =
        std::collections::HashMap::new();
    if ids.is_empty() {
        return Ok(map);
    }
    let id_lookup: std::collections::HashMap<String, ThreadId> =
        ids.iter().map(|id| (id.to_string(), *id)).collect();
    match std::fs::read_dir(base) {
        Ok(entries) => collect_session_files_map(entries, &id_lookup, &mut map)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(map),
        Err(e) => return Err(e),
    }
    for paths in map.values_mut() {
        paths.sort_by(|a, b| sort_session_paths(a, b));
    }
    Ok(map)
}

fn collect_session_files_map(
    entries: std::fs::ReadDir,
    id_lookup: &std::collections::HashMap<String, ThreadId>,
    out: &mut std::collections::HashMap<ThreadId, Vec<PathBuf>>,
) -> std::io::Result<()> {
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_session_files_map(std::fs::read_dir(&path)?, id_lookup, out)?;
        } else if kind.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let matched = match first_line_session_id(&path)? {
                Some(meta) => id_lookup.get(&meta).copied(),
                None => path
                    .file_name()
                    .and_then(|f| f.to_str())
                    .and_then(|f| f.strip_suffix(".jsonl"))
                    .and_then(|stem| {
                        let base_id = stem
                            .rsplit_once('.')
                            .and_then(|(prefix, suffix)| {
                                suffix
                                    .parse::<usize>()
                                    .ok()
                                    .filter(|n| *n >= 1)
                                    .map(|_| prefix)
                            })
                            .unwrap_or(stem);
                        id_lookup.get(base_id).copied()
                    }),
            };
            if let Some(tid) = matched {
                out.entry(tid).or_default().push(path);
            }
        }
    }
    Ok(())
}

fn collect_session_files(
    entries: std::fs::ReadDir,
    id: &ThreadId,
    out: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_session_files(std::fs::read_dir(&path)?, id, out)?;
        } else if kind.is_file() && matching_session_file(&path, id)? {
            out.push(path);
        }
    }
    Ok(())
}

/// 内嵌 `session_meta` 优先；没有元数据时按文件名匹配。
fn matching_session_file(path: &Path, id: &ThreadId) -> std::io::Result<bool> {
    if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
        return Ok(false);
    }
    let id_str = id.to_string();
    Ok(match first_line_session_id(path)? {
        Some(meta) => meta == id_str,
        None => filename_session_match(path, &id_str).is_some(),
    })
}

fn first_line_session_id(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::BufRead;
    let file = std::fs::File::open(path)?;
    let mut line = String::new();
    if std::io::BufReader::new(file).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    // 首行非 session_meta 记录时直接跳过 JSON 反序列化。
    if !line.contains("session_meta") {
        return Ok(None);
    }
    Ok(
        match serde_json::from_str::<RolloutRecord>(line.trim()).ok() {
            Some(RolloutRecord::SessionMeta { session_id, .. }) => Some(session_id.to_string()),
            _ => None,
        },
    )
}

/// 文件名 stem 恰为 `<id>` 或 `<id>.<n>`（`n >= 1`，兼容全部无损轮转分片）。
fn filename_session_match(path: &Path, id_str: &str) -> Option<PathBuf> {
    let file_name = path.file_name()?.to_str()?;
    let stem = file_name.strip_suffix(".jsonl")?;
    if stem == id_str {
        return Some(path.to_path_buf());
    }
    let n = stem
        .strip_prefix(&format!("{id_str}."))?
        .parse::<usize>()
        .ok()?;
    (n >= 1).then(|| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::{MessageRole, TurnId};

    #[tokio::test]
    async fn replays_more_than_three_rotated_segments_in_chronological_order() {
        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("2026").join("12").join("16");
        std::fs::create_dir_all(&day).unwrap();
        let sid = ThreadId::new();
        for (suffix, text) in [
            (".5", "turn-1"),
            (".4", "turn-2"),
            (".3", "turn-3"),
            (".2", "turn-4"),
            (".1", "turn-5"),
            ("", "turn-6"),
        ] {
            let rec =
                RolloutRecord::message(TurnId::new(), MessageRole::User, serde_json::json!(text));
            let line = format!("{}\n", serde_json::to_string(&rec).unwrap());
            std::fs::write(day.join(format!("{sid}{suffix}.jsonl")), line).unwrap();
        }
        let files = session_files(dir.path(), &sid).unwrap();
        assert_eq!(files.len(), 6);
        let records = replay_session(dir.path(), &sid).await.unwrap();
        let texts: Vec<String> = records
            .into_iter()
            .filter_map(|r| match r {
                RolloutRecord::Message { content, .. } => content.as_str().map(str::to_owned),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec!["turn-1", "turn-2", "turn-3", "turn-4", "turn-5", "turn-6"]
        );
    }
}
