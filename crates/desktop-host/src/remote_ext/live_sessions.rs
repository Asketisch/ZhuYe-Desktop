//! Desktop 实时活跃会话列表与单会话快照聚合（供移动端 Web UI 首次接入与断线重连对账）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use zhuye_core::AgentThread;
use zhuye_protocol::{RolloutRecord, ThreadId};
use zhuye_remote_ipc::LiveSessionSummary;

use super::hosted_pool::{HostedSessionPool, find_live_thread};
use super::workspace_scope::{
    MAX_REMOTE_RECORDS_BYTES, MAX_REMOTE_RECORDS_COUNT, cap_rollout_records_for_ipc,
    extract_session_meta_workspace, session_ws_in_shared_roots, shared_workspace_roots,
    verify_session_workspace_access,
};
use crate::services::agent::permission_mode_str;
use crate::services::sessions;
use crate::state::MinimalAgent;

fn lookup_titles(agent: &MinimalAgent) -> HashMap<String, String> {
    if agent.inner.host_workspace.is_isolated() {
        return HashMap::new();
    }
    let Ok(list) = sessions::list_sessions(None, Some(120), None) else {
        return HashMap::new();
    };
    list.into_iter()
        .filter_map(|s| s.title.map(|t| (s.session_id.to_string(), t)))
        .collect()
}

fn build_summary(
    agent: &MinimalAgent,
    sid: ThreadId,
    thread: &Arc<AgentThread>,
    slot: &str,
    titles: &HashMap<String, String>,
) -> LiveSessionSummary {
    let sid_str = sid.to_string();
    let title = titles
        .get(&sid_str)
        .cloned()
        .or_else(|| {
            agent
                .inner
                .sessions
                .live_preview_snapshot(sid)
                .map(|p| p.user_text)
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.chars().take(48).collect())
        })
        .unwrap_or_else(|| sid_str.chars().take(8).collect());
    let mode = permission_mode_str(thread.config().permission_mode()).to_string();
    let workspace = thread.config().workspace.read().display().to_string();
    let model = thread.config().current_model();
    LiveSessionSummary {
        session_id: sid_str,
        title,
        workspace,
        model,
        slot: slot.to_string(),
        running: agent.is_session_running(sid),
        pending_count: thread.pending_interactions().len(),
        permission_mode: Some(mode),
        readonly: slot == "remote" || !agent.remote_config().allow_remote_write,
    }
}

/// 聚合 Desktop 前台、后台保活与独立托管会话列表（严格限制在共享工作区内）。
pub(crate) async fn list_live_sessions(
    agent: &MinimalAgent,
    hosted_pool: &HostedSessionPool,
) -> Vec<LiveSessionSummary> {
    if !agent.remote_config().share_workspaces {
        return Vec::new();
    }
    let roots = shared_workspace_roots(agent);
    let titles = lookup_titles(agent);
    let mut out = Vec::new();

    if let Some(fg_sid) = agent.bound_session_id()
        && let Some(fg_thread) = agent.current_thread()
    {
        let summary = build_summary(agent, fg_sid, &fg_thread, "foreground", &titles);
        if session_ws_in_shared_roots(Some(&summary.workspace), &roots) {
            out.push(summary);
        }
    }

    for (bg_sid, bg_thread) in agent.inner.sessions.list_background_threads() {
        if out.iter().any(|s| s.session_id == bg_sid.to_string()) {
            continue;
        }
        let summary = build_summary(agent, bg_sid, &bg_thread, "background", &titles);
        if session_ws_in_shared_roots(Some(&summary.workspace), &roots) {
            out.push(summary);
        }
    }

    for (h_sid, h_thread) in hosted_pool.active_hosted_summaries(agent).await {
        if out.iter().any(|s| s.session_id == h_sid.to_string()) {
            continue;
        }
        let summary = build_summary(agent, h_sid, &h_thread, "hosted", &titles);
        if session_ws_in_shared_roots(Some(&summary.workspace), &roots) {
            out.push(summary);
        }
    }

    out
}

/// 获取指定会话快照（持久化历史 + 挂起交互 + 运行态 + 权限模式 + 在途流式缓冲）。
pub(crate) async fn session_snapshot(
    agent: &MinimalAgent,
    sid_raw: &str,
    workspace_opt: Option<&str>,
) -> Result<Value, String> {
    if !agent.remote_config().share_workspaces {
        return Err("workspace sharing is disabled on this device".to_string());
    }
    let sid = ThreadId::parse_str(sid_raw.trim())
        .map_err(|_| format!("invalid session id: {sid_raw}"))?;
    let roots = shared_workspace_roots(agent);
    let requested_ws = match workspace_opt.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            Some(super::local_http_rpc::resolve_exact_existing_dir(raw).map_err(|(_, msg)| msg)?)
        }
        None => None,
    };

    let live_thread = find_live_thread(agent, sid);
    let slot = if agent.bound_session_id() == Some(sid) {
        "foreground"
    } else if live_thread.is_some() {
        "background"
    } else {
        "hosted"
    };

    let raw_records: Vec<RolloutRecord> = if agent.inner.host_workspace.is_isolated() {
        Vec::new()
    } else {
        sessions::replay_session_records(sid)
            .await
            .unwrap_or_default()
    };

    let real_ws = match &live_thread {
        Some(t) => Some(t.config().workspace.read().display().to_string()),
        None => extract_session_meta_workspace(&raw_records),
    };
    if live_thread.is_some() || !raw_records.is_empty() {
        verify_session_workspace_access(&roots, real_ws.as_deref(), requested_ws.as_deref())
            .map_err(|(_, msg)| msg)?;
    } else if let Some(req) = requested_ws.as_deref()
        && !roots.iter().any(|r| crate::workspace::same_path(r, req))
    {
        return Err("workspace is not in shared workspace list on this device".to_string());
    }

    let (records, records_truncated) = cap_rollout_records_for_ipc(
        raw_records,
        MAX_REMOTE_RECORDS_BYTES,
        MAX_REMOTE_RECORDS_COUNT,
    );
    let titles = lookup_titles(agent);
    let title = titles.get(&sid.to_string()).cloned();

    let (pending, running, permission_mode, workspace, model, in_flight) = match live_thread {
        Some(t) => (
            t.pending_interactions(),
            agent.is_session_running(sid),
            Some(permission_mode_str(t.config().permission_mode()).to_string()),
            t.config().workspace.read().display().to_string(),
            t.config().current_model(),
            agent.inner.sessions.live_preview_snapshot(sid),
        ),
        None => (
            Vec::new(),
            false,
            None,
            real_ws
                .or_else(|| {
                    requested_ws
                        .as_deref()
                        .map(|p: &Path| p.display().to_string())
                })
                .unwrap_or_default(),
            records
                .iter()
                .find_map(|r| match r {
                    RolloutRecord::SessionMeta { model, .. } => Some(model.clone()),
                    _ => None,
                })
                .unwrap_or_default(),
            None,
        ),
    };

    Ok(json!({
        "session_id": sid.to_string(),
        "title": title,
        "slot": slot,
        "workspace": workspace,
        "model": model,
        "running": running,
        "permission_mode": permission_mode,
        "records": records,
        "records_truncated": records_truncated,
        "pending_interactions": pending,
        "in_flight_preview": in_flight,
    }))
}
