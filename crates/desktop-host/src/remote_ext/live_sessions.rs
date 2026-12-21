//! Desktop 实时活跃会话列表与单会话快照聚合（供移动端 Web UI 首次接入与断线重连对账）。

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};
use zhuye_core::AgentThread;
use zhuye_protocol::{RolloutRecord, ThreadId};
use zhuye_remote_ipc::LiveSessionSummary;

use super::hosted_pool::{HostedSessionPool, find_live_thread};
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
        readonly: false,
    }
}

/// 聚合 Desktop 前台、后台保活、独立托管与嵌套远端占位会话列表。
pub(crate) async fn list_live_sessions(
    agent: &MinimalAgent,
    hosted_pool: &HostedSessionPool,
) -> Vec<LiveSessionSummary> {
    if !agent.remote_config().share_workspaces {
        return Vec::new();
    }
    let titles = lookup_titles(agent);
    let mut out = Vec::new();

    if let Some(fg_sid) = agent.bound_session_id()
        && let Some(fg_thread) = agent.current_thread()
    {
        out.push(build_summary(
            agent,
            fg_sid,
            &fg_thread,
            "foreground",
            &titles,
        ));
    } else if let Some(remote_sid) = agent.foreground_remote_session() {
        let (host, cwd) = agent
            .inner
            .sessions
            .foreground_remote_workspace()
            .unwrap_or_default();
        out.push(LiveSessionSummary {
            session_id: remote_sid.clone(),
            title: format!("[远端] {host}"),
            workspace: cwd,
            model: String::new(),
            slot: "remote".to_string(),
            running: false,
            pending_count: 0,
            permission_mode: None,
            readonly: true,
        });
    }

    for (bg_sid, bg_thread) in agent.inner.sessions.list_background_threads() {
        if out.iter().any(|s| s.session_id == bg_sid.to_string()) {
            continue;
        }
        out.push(build_summary(
            agent,
            bg_sid,
            &bg_thread,
            "background",
            &titles,
        ));
    }

    for (h_sid, h_thread) in hosted_pool.active_hosted_summaries(agent).await {
        if out.iter().any(|s| s.session_id == h_sid.to_string()) {
            continue;
        }
        out.push(build_summary(agent, h_sid, &h_thread, "hosted", &titles));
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
    let live_thread = find_live_thread(agent, sid);
    let slot = if agent.bound_session_id() == Some(sid) {
        "foreground"
    } else if live_thread.is_some() {
        "background"
    } else {
        "hosted"
    };

    let records: Vec<RolloutRecord> = if agent.inner.host_workspace.is_isolated() {
        Vec::new()
    } else {
        sessions::replay_session_records(sid)
            .await
            .unwrap_or_default()
    };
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
            workspace_opt.unwrap_or("").to_string(),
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
        "pending_interactions": pending,
        "in_flight_preview": in_flight,
    }))
}
