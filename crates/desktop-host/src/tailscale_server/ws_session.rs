//! Tailscale P2P 会话 WebSocket 端点（`/v1/ws/session`）。
//!
//! 职责对齐 SSH `zhuye serve` 协议流：
//! 1. 为来访远端工作区按需构建或复用独立的 `HostedSession`（绝不劫持本机 GUI 前台）；
//! 2. 握手即下发 `PluginsConfigured` + `SessionConfigured` JSON 行；
//! 3. 将本线程的单一 `subscribe_session()` 广播扇出到已连接的 WebSocket 客户端，
//!    并把客户端上行的 `Submission` 投递给托管 `AgentThread`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, broadcast};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use zhuye_core::AgentThread;
use zhuye_protocol::{
    EVENT_ID_NONE, Event, EventMsg, Op, PermissionMode, PluginsConfiguredEvent, RolloutRecord,
    Submission, ThreadId,
};

use crate::state::MinimalAgent;

pub(crate) struct HostedSession {
    sid: ThreadId,
    workspace: PathBuf,
    thread: Arc<AgentThread>,
    event_tx: broadcast::Sender<Event>,
}

/// 同账户远端托管会话池（生命周期随 server，避免与本机 GUI 前台互相干扰）。
#[derive(Default)]
pub(crate) struct HostedSessionPool {
    sessions: Mutex<HashMap<ThreadId, Arc<HostedSession>>>,
}

impl HostedSessionPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) async fn get_or_create(
        &self,
        agent: &MinimalAgent,
        workspace: PathBuf,
        sid: ThreadId,
    ) -> anyhow::Result<Arc<HostedSession>> {
        let mut guard = self.sessions.lock().await;
        if let Some(existing) = guard.get(&sid)
            && !existing.thread.cancel_token().is_cancelled()
            && crate::workspace::same_path(&existing.workspace, &workspace)
        {
            return Ok(existing.clone());
        }

        let (preload, initial_mode, hydrated) = load_recovery_materials(agent, sid).await;
        let thread = crate::state::construct::hosted::construct_hosted_thread(
            agent,
            workspace.clone(),
            sid,
            preload,
            initial_mode,
        )?;
        if let Some(h) = hydrated {
            zhuye_core::SessionLedger::apply_hydrated_to_config(&h, thread.config(), false);
            *thread.config().pre_hydrated.lock() = Some(h);
        }

        let (event_tx, _) = broadcast::channel::<Event>(512);
        // 严格保持单线程单一 forwarder，避免重连时出现重复 delta 广播。
        let mut session_rx = thread.subscribe_session();
        let tx_clone = event_tx.clone();
        agent.spawn_task(async move {
            while let Some(event) = session_rx.recv().await {
                if is_turn_only_response(&event) {
                    continue;
                }
                let _ = tx_clone.send(event);
            }
        });

        let entry = Arc::new(HostedSession {
            sid,
            workspace,
            thread,
            event_tx,
        });
        guard.insert(sid, entry.clone());
        Ok(entry)
    }

    pub(crate) async fn shutdown_all(&self) {
        let mut guard = self.sessions.lock().await;
        for (_, session) in guard.drain() {
            session.thread.cancel_token().cancel();
        }
    }
}

fn is_turn_only_response(event: &Event) -> bool {
    event.id != EVENT_ID_NONE
        && matches!(
            event.msg,
            EventMsg::SideChannelStarted(_)
                | EventMsg::SideChannelFinished(_)
                | EventMsg::SideChannelStatus(_)
                | EventMsg::PluginState(_)
                | EventMsg::Error(_)
                | EventMsg::PromptList(_)
                | EventMsg::PromptSwitched(_)
        )
}

async fn load_recovery_materials(
    agent: &MinimalAgent,
    sid: ThreadId,
) -> (
    Vec<zhuye_llm::ChatMessage>,
    Option<PermissionMode>,
    Option<zhuye_core::HydratedSession>,
) {
    if agent.inner.host_workspace.is_isolated() {
        return (Vec::new(), None, None);
    }
    let Some(base) = crate::session_replay::sessions_base() else {
        return (Vec::new(), None, None);
    };
    let Ok(records) = crate::session_replay::replay_session(&base, &sid).await else {
        return (Vec::new(), None, None);
    };
    if records.is_empty() {
        return (Vec::new(), None, None);
    }
    let hydrated = zhuye_core::SessionLedger::hydrate_from_records(sid, &records);
    let initial_mode = records.iter().rev().find_map(|r| match r {
        RolloutRecord::PermissionModeChanged { to, .. } => Some(match to {
            PermissionMode::Bypass => PermissionMode::Prompt,
            other => *other,
        }),
        _ => None,
    });
    let preload = hydrated.initial_messages.clone();
    (preload, initial_mode, Some(hydrated))
}

fn build_handshake_events(agent: &MinimalAgent, hosted: &HostedSession) -> (Event, Event) {
    let model = hosted.thread.config().current_model();
    let provider = model
        .split_once('/')
        .map_or_else(|| "unknown".to_string(), |(p, _)| p.to_string());
    let mut sc = hosted
        .thread
        .config()
        .session_configured_event(model, provider);
    sc.session_id = hosted.sid;
    let _ = agent;
    let ev1 = Event {
        id: EVENT_ID_NONE.to_string(),
        seq: 0,
        msg: EventMsg::PluginsConfigured(PluginsConfiguredEvent::default()),
    };
    let ev2 = Event {
        id: EVENT_ID_NONE.to_string(),
        seq: 1,
        msg: EventMsg::SessionConfigured(sc),
    };
    (ev1, ev2)
}

fn write_not_allowed_error(sub_id: &str, msg: &str) -> Event {
    Event {
        id: sub_id.to_string(),
        seq: 0,
        msg: EventMsg::Error(zhuye_protocol::ErrorEvent {
            code: "tailscale_peer_error".to_string(),
            message: msg.to_string(),
            details: None,
        }),
    }
}

/// 处理一条 `/v1/ws/session` 长连接。
pub(crate) async fn handle_ws_session(
    mut ws: WebSocketStream<TcpStream>,
    agent: MinimalAgent,
    pool: Arc<HostedSessionPool>,
    query: HashMap<String, String>,
) {
    if !agent.remote_config().share_workspaces {
        let ev = write_not_allowed_error(EVENT_ID_NONE, "workspace sharing disabled on peer");
        if let Ok(text) = serde_json::to_string(&ev) {
            let _ = ws.send(Message::Text(text.into())).await;
        }
        let _ = ws.close(None).await;
        return;
    }

    let raw_ws = query.get("workspace").map(String::as_str).unwrap_or("");
    let workspace = match std::fs::canonicalize(Path::new(raw_ws)) {
        Ok(p) if p.is_dir() => p,
        _ => {
            let ev = write_not_allowed_error(
                EVENT_ID_NONE,
                &format!("workspace directory not found: {raw_ws}"),
            );
            if let Ok(text) = serde_json::to_string(&ev) {
                let _ = ws.send(Message::Text(text.into())).await;
            }
            let _ = ws.close(None).await;
            return;
        }
    };

    let sid = query
        .get("session_id")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| ThreadId::parse_str(s).ok())
        .unwrap_or_default();

    let hosted = match pool.get_or_create(&agent, workspace, sid).await {
        Ok(s) => s,
        Err(e) => {
            let ev = write_not_allowed_error(
                EVENT_ID_NONE,
                &format!("construct hosted session failed: {e}"),
            );
            if let Ok(text) = serde_json::to_string(&ev) {
                let _ = ws.send(Message::Text(text.into())).await;
            }
            let _ = ws.close(None).await;
            return;
        }
    };

    let (ev1, ev2) = build_handshake_events(&agent, &hosted);
    for ev in [ev1, ev2] {
        if let Ok(text) = serde_json::to_string(&ev)
            && ws.send(Message::Text(text.into())).await.is_err()
        {
            return;
        }
    }

    let mut rx = hosted.event_tx.subscribe();
    let (mut ws_sink, mut ws_stream) = ws.split();

    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(ev) => {
                        if let Ok(text) = serde_json::to_string(&ev)
                            && ws_sink.send(Message::Text(text.into())).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(sid = %hosted.sid, skipped, "tailscale ws_session lagged");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            frame = ws_stream.next() => {
                match frame {
                    Some(Ok(Message::Text(txt))) => {
                        let sub: Submission = match serde_json::from_str(&txt) {
                            Ok(s) => s,
                            Err(e) => {
                                let ev = write_not_allowed_error(
                                    EVENT_ID_NONE,
                                    &format!("invalid submission json: {e}"),
                                );
                                if let Ok(err_txt) = serde_json::to_string(&ev) {
                                    let _ = ws_sink.send(Message::Text(err_txt.into())).await;
                                }
                                continue;
                            }
                        };
                        if !agent.remote_config().allow_remote_write
                            && matches!(
                                sub.op,
                                Op::UserInput { .. } | Op::Steer { .. } | Op::ToolApproval { .. }
                            )
                        {
                            let ev = write_not_allowed_error(
                                &sub.id,
                                "remote execution disabled (allow_remote_write=false)",
                            );
                            if let Ok(err_txt) = serde_json::to_string(&ev) {
                                let _ = ws_sink.send(Message::Text(err_txt.into())).await;
                            }
                            continue;
                        }
                        let is_shutdown = matches!(sub.op, Op::Shutdown);
                        let mut handle = hosted.thread.submit(sub).await;
                        if is_shutdown {
                            hosted.thread.cancel_token().cancel();
                            break;
                        }
                        let tx = hosted.event_tx.clone();
                        agent.spawn_task(async move {
                            while let Some(ev) = handle.next().await {
                                if is_turn_only_response(&ev) {
                                    let _ = tx.send(ev);
                                }
                            }
                        });
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }
}
