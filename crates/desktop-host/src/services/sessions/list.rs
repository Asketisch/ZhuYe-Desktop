//! 活跃与归档 session 列表查询（标题精化、空壳过滤与游标分页）。

use std::path::PathBuf;

use zhuye_protocol::SessionInfo;
use zhuye_rollout::index as rollout_index;

use super::titles::{refine_session_titles, refine_session_titles_with_activity};
use crate::error::{HostError, HostResult};
use crate::session_replay::sessions_base;

/// 归档根目录（位于 sessions 树之外，保证不被 `list_sessions` / `replay` 误命中）。
pub(super) fn archive_base() -> Option<PathBuf> {
    let base = sessions_base()?;
    Some(base.parent()?.join("sessions-archive"))
}

/// 列出 session，支持可选 `workspace` 过滤与 `limit`/`offset` 分页。
pub fn list_sessions(
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>> {
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    list_sessions_in_base(&base, workspace, limit, offset)
}

/// 列出满足前置过滤条件的 session（在标题精化与正文扫描前过滤，避免扫描非共享会话内容）。
pub(crate) fn list_sessions_matching<F>(
    pred: F,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>>
where
    F: Fn(&SessionInfo) -> bool,
{
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    list_sessions_matching_in_base(&base, pred, limit, offset)
}

pub(crate) fn list_sessions_matching_in_base<F>(
    base: &std::path::Path,
    pred: F,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>>
where
    F: Fn(&SessionInfo) -> bool,
{
    let mut all = rollout_index::list_sessions(base).map_err(HostError::from)?;
    all.retain(pred);

    let active_ids = refine_session_titles_with_activity(base, &mut all);
    all.retain(|s| {
        s.title.is_some()
            || s.parent_session_id.is_some()
            || active_ids.contains(&s.session_id.to_string())
    });
    let off = offset.unwrap_or(0);
    if off >= all.len() {
        return Ok(Vec::new());
    }
    if off > 0 {
        all = all.split_off(off);
    }
    if let Some(n) = limit
        && n < all.len()
    {
        all.truncate(n);
    }
    Ok(all)
}

pub(crate) fn list_sessions_in_base(
    base: &std::path::Path,
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>> {
    match workspace {
        Some(ws) if !ws.is_empty() => list_sessions_matching_in_base(
            base,
            |s| s.workspace.as_deref() == Some(ws),
            limit,
            offset,
        ),
        _ => list_sessions_matching_in_base(base, |_| true, limit, offset),
    }
}

/// 列出已归档 session（按 `started_at` 倒序，标题精化规则与活跃列表一致）。
pub fn list_archived_sessions(workspace: Option<&str>) -> HostResult<Vec<SessionInfo>> {
    let base = archive_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let mut all = match workspace {
        Some(ws) if !ws.is_empty() => rollout_index::list_sessions_in_workspace(&base, ws),
        _ => rollout_index::list_sessions(&base),
    }
    .map_err(HostError::from)?;
    refine_session_titles(&base, &mut all);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord, ThreadId, TurnId};

    #[test]
    fn list_sessions_retains_assistant_or_tool_only_and_filters_empty_shell() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let day = base.join("2026").join("12").join("03");
        std::fs::create_dir_all(&day).unwrap();

        // 1) 仅含助手回复（含 thinking 块），无 user 消息与 .name 侧车：应保留并派生正文标题。
        let assist_id = ThreadId::new();
        let assist_meta = RolloutRecord::SessionMeta {
            parent_session_id: None,
            session_id: assist_id,
            model: "gpt-test".into(),
            started_at: chrono::Utc::now(),
            workspace: Some("/ws/pages".into()),
        };
        let assist_msg = RolloutRecord::Message {
            turn_id: TurnId::new(),
            role: MessageRole::Assistant,
            content: serde_json::to_value(vec![
                ContentBlock::Text {
                    text: "<thinking>\n内部思考过程\n</thinking>".into(),
                },
                ContentBlock::Text {
                    text: "我会先核对仓库约定与榜单结构".into(),
                },
            ])
            .unwrap(),
        };
        std::fs::write(
            day.join(format!("{assist_id}.jsonl")),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&assist_meta).unwrap(),
                serde_json::to_string(&assist_msg).unwrap()
            ),
        )
        .unwrap();

        // 2) 仅含图像附件与工具调用（无任何文本）：应保留而不被误判为空壳。
        let img_id = ThreadId::new();
        let img_meta = RolloutRecord::SessionMeta {
            parent_session_id: None,
            session_id: img_id,
            model: "gpt-test".into(),
            started_at: chrono::Utc::now() - chrono::Duration::seconds(1),
            workspace: Some("/ws/pages".into()),
        };
        let img_msg = RolloutRecord::Message {
            turn_id: TurnId::new(),
            role: MessageRole::User,
            content: serde_json::json!([{"type": "image", "data": "AA==", "mime_type": "image/png"}]),
        };
        std::fs::write(
            day.join(format!("{img_id}.jsonl")),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&img_meta).unwrap(),
                serde_json::to_string(&img_msg).unwrap()
            ),
        )
        .unwrap();

        // 3) 纯空壳会话（仅 SessionMeta + PromptSelectionChanged）：应继续被过滤。
        let shell_id = ThreadId::new();
        let shell_meta = RolloutRecord::SessionMeta {
            parent_session_id: None,
            session_id: shell_id,
            model: "gpt-test".into(),
            started_at: chrono::Utc::now() - chrono::Duration::seconds(2),
            workspace: Some("/ws/pages".into()),
        };
        let shell_sel = RolloutRecord::PromptSelectionChanged { selection: None };
        std::fs::write(
            day.join(format!("{shell_id}.jsonl")),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&shell_meta).unwrap(),
                serde_json::to_string(&shell_sel).unwrap()
            ),
        )
        .unwrap();

        let listed = list_sessions_in_base(base, Some("/ws/pages"), None, None).unwrap();
        let ids: Vec<ThreadId> = listed.iter().map(|s| s.session_id).collect();
        assert!(ids.contains(&assist_id), "仅含助手消息的导入会话应可见");
        assert!(ids.contains(&img_id), "无文本但含对话消息的会话应保留");
        assert!(!ids.contains(&shell_id), "纯空壳会话仍应过滤");

        let assist_info = listed.iter().find(|s| s.session_id == assist_id).unwrap();
        assert_eq!(
            assist_info.title.as_deref(),
            Some("我会先核对仓库约定与榜单结构")
        );
    }
}
