//! 远程会话前景插槽与 `remote_ext` Sidecar IPC 委托门面。

#[cfg(test)]
use zhuye_protocol::Event;
use zhuye_protocol::{RolloutRecord, Submission};
use zhuye_remote_ipc::{
    RemoteConnectedSessionDto, RemoteSessionInfo, SidecarRequest, SidecarResponse,
};

use super::MinimalAgent;
use super::remote_target::RemoteTargetRef;
use crate::remote_ext::{
    call_sidecar, has_tracked_remote_sid, track_remote_sid, try_call_if_running, untrack_remote_sid,
};

/// 当前前台远程会话 ID。
pub fn foreground_remote(agent: &MinimalAgent) -> Option<String> {
    agent.sessions().foreground_remote()
}

/// 置前台远程会话；`None` = 切回本地会话时清除。
pub fn set_foreground_remote(agent: &MinimalAgent, sid: Option<String>) {
    agent.sessions().set_foreground_remote(sid);
}

/// 在宿主侧登记已由 Sidecar 建连/恢复的远程会话元数据并记录常用工作区。
pub(crate) fn record_connected_remote_session(
    agent: &MinimalAgent,
    dto: &RemoteConnectedSessionDto,
    unhide_ws: bool,
) {
    track_remote_sid(agent, &dto.sid);
    let norm_cwd = crate::workspace::normalize_remote_path(&dto.cwd);
    if !norm_cwd.is_empty() {
        agent.inner.host_workspace.record_remote_workspace_used(
            &dto.host_name,
            &norm_cwd,
            unhide_ws,
        );
    }
    let started_at = dto
        .started_at_rfc3339
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(chrono::Utc::now);
    agent
        .sessions()
        .upsert_remote_session_meta(super::RemoteSessionSummary {
            session_id: dto.sid.clone(),
            model: dto.model.clone(),
            started_at,
            message_count: dto.message_count,
            title: dto.title.clone(),
            workspace: (!norm_cwd.is_empty()).then_some(norm_cwd),
            host: dto.host_name.clone(),
        });
}

/// 将指定远程会话 `sid` 绑定为前台，并把其 `(host, cwd)` 同步写入工作区前景槽。
pub async fn bind_foreground_remote(agent: &MinimalAgent, sid: &str) {
    let mut ws = agent.remote_session_workspace(sid);
    if ws.is_none()
        && let Some(Ok(SidecarResponse::RemoteSessions(list))) =
            try_call_if_running(agent, SidecarRequest::RemoteListSessions).await
        && let Some(rec) = list.into_iter().find(|r| r.sid == sid)
    {
        ws = Some((rec.host, rec.cwd));
    }
    if let Some((ref host, ref cwd)) = ws {
        agent
            .inner
            .host_workspace
            .record_remote_workspace_used(host, cwd, false);
    }
    agent.sessions().set_foreground_remote_target_ws(ws);
    agent
        .sessions()
        .set_foreground_remote(Some(sid.to_string()));
}

/// 读取当前前景远程目标引用 `(host_key, cwd, is_tailscale)`（纯内存读取，不触发冷启动）。
pub async fn foreground_remote_target_kind(agent: &MinimalAgent) -> Option<RemoteTargetRef> {
    if let Some(sid) = foreground_remote(agent) {
        if let Some((host, cwd)) = agent
            .foreground_remote_workspace()
            .or_else(|| agent.remote_session_workspace(&sid))
        {
            return Some(RemoteTargetRef::from_host_and_cwd(host, cwd));
        }
        if let Some(Ok(SidecarResponse::RemoteSessions(list))) =
            try_call_if_running(agent, SidecarRequest::RemoteListSessions).await
            && let Some(rec) = list.into_iter().find(|r| r.sid == sid)
        {
            return Some(RemoteTargetRef::from_host_and_cwd(rec.host, rec.cwd));
        }
        return None;
    }
    agent
        .foreground_remote_workspace()
        .map(|(host, cwd)| RemoteTargetRef::from_host_and_cwd(host, cwd))
}

/// 断开并移除远程会话。
pub async fn disconnect(agent: &MinimalAgent, sid: &str) -> Result<(), String> {
    untrack_remote_sid(agent, sid);
    let _ = call_sidecar(
        agent,
        SidecarRequest::RemoteDisconnect {
            sid: sid.to_string(),
        },
    )
    .await
    .map_err(|e| e.msg)?;
    agent.sessions().remove_remote_session_meta(sid);
    agent.sessions().set_foreground_remote_if(sid, None);
    Ok(())
}

/// 读取远端会话已缓存或现场拉取的 Rollout 回放记录。
pub async fn take_or_fetch_remote_records(agent: &MinimalAgent, sid: &str) -> Vec<RolloutRecord> {
    let Some(Ok(SidecarResponse::RolloutRecords(records))) = try_call_if_running(
        agent,
        SidecarRequest::RemoteTakeReplay {
            sid: sid.to_string(),
        },
    )
    .await
    else {
        return Vec::new();
    };
    if !records.is_empty()
        && let Some((host, cwd)) = agent
            .remote_session_workspace(sid)
            .or_else(|| agent.foreground_remote_workspace())
    {
        let existing = agent
            .remote_session_summaries()
            .into_iter()
            .find(|s| s.session_id == sid);
        agent
            .sessions()
            .upsert_remote_session_meta(super::RemoteSessionSummary {
                session_id: sid.to_string(),
                model: existing
                    .as_ref()
                    .map(|e| e.model.clone())
                    .unwrap_or_default(),
                started_at: existing
                    .as_ref()
                    .map(|e| e.started_at)
                    .unwrap_or_else(chrono::Utc::now),
                message_count: records.len(),
                title: existing.and_then(|e| e.title),
                workspace: Some(crate::workspace::normalize_remote_path(&cwd)),
                host,
            });
    }
    records
}

/// 切换活跃远程会话工作目录。
pub async fn update_session_cwd(agent: &MinimalAgent, sid: &str, new_cwd: String) -> bool {
    let resp = call_sidecar(
        agent,
        SidecarRequest::RemoteSwitchCwd {
            sid: sid.to_string(),
            new_cwd,
        },
    )
    .await;
    let Ok(SidecarResponse::TargetMeta {
        host_display, cwd, ..
    }) = resp
    else {
        return false;
    };
    let norm = crate::workspace::normalize_remote_path(&cwd);
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used(&host_display, &norm, false);
    agent
        .sessions()
        .update_remote_session_meta_cwd(sid, norm.clone());
    if foreground_remote(agent).as_deref() == Some(sid) {
        agent
            .sessions()
            .set_foreground_remote_target_ws(Some((host_display, norm)));
    }
    true
}

/// 列出 Sidecar 当前保活的全部远程会话（未运行 Sidecar 时零开销返回空）。
pub async fn active_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionInfo> {
    let foreground = foreground_remote(agent);
    let Some(Ok(SidecarResponse::RemoteSessions(mut list))) =
        try_call_if_running(agent, SidecarRequest::RemoteListSessions).await
    else {
        return Vec::new();
    };
    for item in &mut list {
        item.is_foreground = foreground.as_deref() == Some(item.sid.as_str());
    }
    list
}

/// `sid` 是否为已知远程会话（先查内存跟踪表，仅 Sidecar 已启动时才追加跨进程询问）。
pub async fn is_remote_session(agent: &MinimalAgent, sid: &str) -> bool {
    if foreground_remote(agent).as_deref() == Some(sid) || has_tracked_remote_sid(agent, sid) {
        return true;
    }
    matches!(
        try_call_if_running(
            agent,
            SidecarRequest::RemoteIsSession {
                sid: sid.to_string(),
            },
        )
        .await,
        Some(Ok(SidecarResponse::Bool(true)))
    )
}

/// 将 `Submission` 投递至 Sidecar 远程会话通道。
pub async fn submit_to_session(
    agent: &MinimalAgent,
    sid: &str,
    submission: Submission,
) -> anyhow::Result<()> {
    let is_input = matches!(submission.op, zhuye_protocol::Op::UserInput { .. });
    let preview = is_input
        .then(|| super::session_coordinator::remote_meta::preview_title_from_op(&submission.op))
        .flatten();
    call_sidecar(
        agent,
        SidecarRequest::RemoteSubmit {
            sid: sid.to_string(),
            submission: Box::new(submission),
        },
    )
    .await
    .map_err(|e| anyhow::anyhow!(e.msg))?;
    if is_input {
        agent
            .sessions()
            .touch_remote_session_input(sid, preview.as_deref());
    }
    Ok(())
}

/// 路由远端事件到统一作用域通道（供核心测试与兼容调用复用）。
#[cfg(test)]
pub(crate) fn route_remote_event(agent: &MinimalAgent, sid: &str, event: Event) {
    let is_fg = foreground_remote(agent).as_deref() == Some(sid);
    agent.sessions().emit_scoped_remote_event(sid, is_fg, event);
}
