//! Tailscale 同账号跨桌面端 P2P 远程会话管理与端点注册表。

pub(crate) mod client;
pub(crate) mod ws_client;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::mpsc;
use zhuye_protocol::{RolloutRecord, Submission};

pub(crate) use self::ws_client::TailscaleSessionHandle;
use crate::state::MinimalAgent;
use crate::state::remote::{RemoteConnectStage, RemoteSessionRecord};
use crate::state::remote_target::{
    TailscalePeerEndpoint, parse_tailscale_peer_key, tailscale_peer_key,
};
use crate::state::session_coordinator::remote_meta::summary_from_rollout;

/// 保存在 `RemoteManager` 内的 Tailscale P2P 状态。
#[derive(Default)]
pub struct TailscaleRemoteManager {
    pub(crate) endpoints: HashMap<String, TailscalePeerEndpoint>,
    pub(crate) sessions: HashMap<String, Arc<TailscaleSessionHandle>>,
    pub(crate) rollout_cache: HashMap<String, Vec<RolloutRecord>>,
}

fn peers_file() -> Option<PathBuf> {
    zhuye_config::paths::data_path(&["tailscale-peers.json"])
}

/// 读取持久化保存的对端节点端点（缺失则返回空表）。
pub fn load_persisted_peers() -> HashMap<String, TailscalePeerEndpoint> {
    let Some(path) = peers_file() else {
        return HashMap::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str::<Vec<TailscalePeerEndpoint>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .map(|ep| (tailscale_peer_key(&ep.node_id), ep))
        .collect()
}

fn save_persisted_peers(map: &HashMap<String, TailscalePeerEndpoint>) -> Result<(), String> {
    let Some(path) = peers_file() else {
        return Ok(());
    };
    let list: Vec<&TailscalePeerEndpoint> = map.values().collect();
    let json = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    crate::persistence::write_atomic(&path, json.as_bytes())
        .map_err(|e| format!("保存 tailscale-peers.json 失败: {e}"))
}

/// 将发现或选定的对端端点注册到代理内存并在非隔离态持久化至 `$ZHUYE_HOME/tailscale-peers.json`。
pub async fn register_endpoint(agent: &MinimalAgent, endpoint: TailscalePeerEndpoint) -> String {
    let key = tailscale_peer_key(&endpoint.node_id);
    let mut manager = agent.inner.remote_manager.lock().await;
    manager
        .tailscale
        .endpoints
        .insert(key.clone(), endpoint.clone());
    if !agent.inner.host_workspace.is_isolated() {
        let mut disk = load_persisted_peers();
        disk.insert(key.clone(), endpoint);
        if let Err(e) = save_persisted_peers(&disk) {
            tracing::warn!("{e}");
        }
    }
    key
}

/// 按 `ts:<node_id>` 解析内存或持久化注册表中的对端节点端点。
pub async fn resolve_endpoint(
    agent: &MinimalAgent,
    host_key: &str,
) -> Option<TailscalePeerEndpoint> {
    let node_id = parse_tailscale_peer_key(host_key)?;
    let key = tailscale_peer_key(node_id);
    let mut manager = agent.inner.remote_manager.lock().await;
    if let Some(ep) = manager.tailscale.endpoints.get(&key) {
        return Some(ep.clone());
    }
    if !agent.inner.host_workspace.is_isolated()
        && let Some(ep) = load_persisted_peers().remove(&key)
    {
        manager.tailscale.endpoints.insert(key, ep.clone());
        return Some(ep);
    }
    None
}

/// 查询当前前台远程目标是否为 Tailscale 对端节点。
pub(crate) async fn foreground_target(
    agent: &MinimalAgent,
) -> Option<(TailscalePeerEndpoint, String)> {
    if let Some(sid) = crate::state::remote::foreground_remote(agent) {
        let manager = agent.inner.remote_manager.lock().await;
        if let Some(h) = manager.tailscale.sessions.get(&sid) {
            return Some((h.endpoint.clone(), h.current_cwd()));
        }
        return None;
    }
    if let Some((host_key, cwd)) = agent.foreground_remote_workspace()
        && parse_tailscale_peer_key(&host_key).is_some()
        && let Some(ep) = resolve_endpoint(agent, &host_key).await
    {
        return Some((ep, cwd));
    }
    None
}

/// 建连或恢复 Tailscale P2P `/v1/ws/session`。
pub async fn connect_or_resume_with_progress(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    resume_sid: Option<&str>,
    progress_tx: Option<&mpsc::UnboundedSender<RemoteConnectStage>>,
) -> Result<String, String> {
    let sid =
        ws_client::connect_or_resume_ws(agent, endpoint, cwd, resume_sid, progress_tx).await?;
    let peer_key = tailscale_peer_key(&endpoint.node_id);
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used(&peer_key, cwd, false);
    Ok(sid)
}

/// 将指定 Tailscale P2P 会话设为前台会话。
pub async fn bind_foreground(agent: &MinimalAgent, sid: &str) -> bool {
    let ws = {
        let manager = agent.inner.remote_manager.lock().await;
        manager
            .tailscale
            .sessions
            .get(sid)
            .map(|h| (h.peer_key.clone(), h.current_cwd()))
    };
    let Some((host, cwd)) = ws else {
        return false;
    };
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used(&host, &cwd, false);
    agent
        .sessions()
        .set_foreground_remote_target_ws(Some((host, cwd)));
    agent
        .sessions()
        .set_foreground_remote(Some(sid.to_string()));
    true
}

/// 提取或经 HTTP 拉取 Tailscale P2P 会话回放记录。
pub async fn take_or_fetch_records(agent: &MinimalAgent, sid: &str) -> Option<Vec<RolloutRecord>> {
    let (cached, meta_info) = {
        let mut manager = agent.inner.remote_manager.lock().await;
        let cached = manager.tailscale.rollout_cache.remove(sid);
        let h = manager
            .tailscale
            .sessions
            .get(sid)
            .map(|s| (s.endpoint.clone(), s.peer_key.clone(), s.current_cwd()));
        (cached, h)
    };
    let (endpoint, peer_key, cwd) = meta_info?;
    let records = match cached {
        Some(r) => r,
        None => client::replay_records(&endpoint, sid)
            .await
            .unwrap_or_default(),
    };
    if !records.is_empty() {
        let meta = summary_from_rollout(&records);
        let ws = if !cwd.trim().is_empty() {
            Some(crate::workspace::normalize_remote_path(&cwd))
        } else {
            meta.workspace
                .map(|w| crate::workspace::normalize_remote_path(&w))
        };
        agent
            .sessions()
            .upsert_remote_session_meta(crate::state::RemoteSessionSummary {
                session_id: sid.to_string(),
                model: meta.model.unwrap_or_default(),
                started_at: meta.started_at.unwrap_or_else(chrono::Utc::now),
                message_count: meta.message_count,
                title: meta.title,
                workspace: ws,
                host: peer_key,
            });
    }
    Some(records)
}

pub(crate) async fn is_session(agent: &MinimalAgent, sid: &str) -> bool {
    let manager = agent.inner.remote_manager.lock().await;
    manager.tailscale.sessions.contains_key(sid)
}

pub(crate) async fn submit_to_session(
    agent: &MinimalAgent,
    sid: &str,
    submission: Submission,
) -> Option<anyhow::Result<()>> {
    let handle = {
        let manager = agent.inner.remote_manager.lock().await;
        manager.tailscale.sessions.get(sid).cloned()
    }?;
    let is_input = matches!(submission.op, zhuye_protocol::Op::UserInput { .. });
    let preview = is_input
        .then(|| {
            crate::state::session_coordinator::remote_meta::preview_title_from_op(&submission.op)
        })
        .flatten();
    let res = handle.send_submission(submission);
    if res.is_ok() && is_input {
        agent
            .sessions()
            .touch_remote_session_input(sid, preview.as_deref());
    }
    Some(res)
}

pub(crate) async fn disconnect(agent: &MinimalAgent, sid: &str) -> Option<Result<(), String>> {
    let handle = {
        let mut manager = agent.inner.remote_manager.lock().await;
        manager.tailscale.rollout_cache.remove(sid);
        manager.tailscale.sessions.remove(sid)
    }?;
    let _ = handle.send_submission(Submission::with_id(
        "ts-disconnect",
        zhuye_protocol::Op::Shutdown,
    ));
    handle.cancel.cancel();
    agent.sessions().remove_remote_session_meta(sid);
    agent.sessions().set_foreground_remote_if(sid, None);
    Some(Ok(()))
}

pub(crate) async fn update_session_cwd(agent: &MinimalAgent, sid: &str, new_cwd: &str) -> bool {
    let norm = crate::workspace::normalize_remote_path(new_cwd);
    let peer_key_opt = {
        let manager = agent.inner.remote_manager.lock().await;
        if let Some(h) = manager.tailscale.sessions.get(sid) {
            *h.cwd.lock() = norm.clone();
            Some(h.peer_key.clone())
        } else {
            None
        }
    };
    let Some(peer_key) = peer_key_opt else {
        return false;
    };
    agent
        .inner
        .host_workspace
        .record_remote_workspace_used(&peer_key, &norm, false);
    agent
        .sessions()
        .update_remote_session_meta_cwd(sid, norm.clone());
    if crate::state::remote::foreground_remote(agent).as_deref() == Some(sid) {
        agent
            .sessions()
            .set_foreground_remote_target_ws(Some((peer_key, norm)));
    }
    true
}

pub(crate) async fn active_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionRecord> {
    let manager = agent.inner.remote_manager.lock().await;
    manager
        .tailscale
        .sessions
        .iter()
        .map(|(sid, h)| RemoteSessionRecord {
            sid: sid.clone(),
            host: h.peer_key.clone(),
            cwd: h.current_cwd(),
            connected: h.is_connected(),
            disconnect_reason: h.disconnect_reason(),
        })
        .collect()
}
