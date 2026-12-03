//! 活跃与归档 session 列表查询（标题精化、空壳过滤与游标分页）。

use std::path::PathBuf;

use zhuye_protocol::SessionInfo;
use zhuye_rollout::index as rollout_index;

use super::titles::refine_session_titles;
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
    let mut all = match workspace {
        Some(ws) if !ws.is_empty() => rollout_index::list_sessions_in_workspace(&base, ws),
        _ => rollout_index::list_sessions(&base),
    }
    .map_err(HostError::from)?;

    refine_session_titles(&base, &mut all);
    all.retain(|s| s.title.is_some() || s.parent_session_id.is_some());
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
