//! 入站 P2P `/v1/ws/session` 托管线程/实时附加与 `/v1/ws/pty` 本地终端池。
//!
//! 生命周期隔离原则：
//! - `LiveAttached`（命中 Desktop 当前前台/后台保活 `AgentThread`）：仅附加订阅与提交，
//!   WebSocket 断开或收到 `Op::Shutdown` 时绝不取消/销毁桌面端主会话；
//! - `IsolatedHosted`（历史或新建工作区独立线程）：完全独立于 GUI 前台，断开即关闭。

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{Mutex, mpsc};
use zhuye_core::AgentThread;
use zhuye_protocol::{
    CustomEvent, EVENT_ID_NONE, Event, EventMsg, Op, PermissionMode, PluginsConfiguredEvent,
    RolloutRecord, Submission, ThreadId,
};
use zhuye_remote_ipc::{HostPushEvent, HostToRemoteMsg, encode_frame};

use super::live_preview::extract_op_user_text;
use super::local_http_rpc::resolve_exact_existing_dir;
use super::workspace_scope::{
    extract_session_meta_workspace, is_exact_shared_root, require_shared_workspace,
    shared_workspace_roots, verify_session_workspace_access,
};
use crate::state::MinimalAgent;

/// 宿主向 Sidecar 写入帧的共享有界发送句柄（满时丢弃高流量推送并记录告警，防 OOM）。
pub type SidecarFrameTx = mpsc::Sender<Vec<u8>>;

enum StreamBacking {
    LiveAttached {
        sid: ThreadId,
        thread: Arc<AgentThread>,
        forward_abort: tokio::task::AbortHandle,
    },
    IsolatedHosted {
        sid: ThreadId,
        thread: Arc<AgentThread>,
        forward_abort: tokio::task::AbortHandle,
    },
}

impl StreamBacking {
    fn sid(&self) -> ThreadId {
        match self {
            Self::LiveAttached { sid, .. } | Self::IsolatedHosted { sid, .. } => *sid,
        }
    }
    fn thread(&self) -> &Arc<AgentThread> {
        match self {
            Self::LiveAttached { thread, .. } | Self::IsolatedHosted { thread, .. } => thread,
        }
    }
    fn is_live(&self) -> bool {
        matches!(self, Self::LiveAttached { .. })
    }
}

/// 当 `allow_remote_write = false` 时仅放行的只读查询类 `Op`（与 `remote-host` 白名单对齐）。
fn is_readonly_op(op: &Op) -> bool {
    matches!(
        op,
        Op::QueryPendingInteractions
            | Op::QuerySubagents { .. }
            | Op::QuerySideChannels { .. }
            | Op::QueryPlugins
            | Op::QueryGuardStats
    )
}

/// Sidecar 入站 P2P 与移动端 Web 会话托管池。
#[derive(Default)]
pub(crate) struct HostedSessionPool {
    streams: Mutex<HashMap<u64, Arc<StreamBacking>>>,
}

impl HostedSessionPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) async fn active_hosted_summaries(
        &self,
        agent: &MinimalAgent,
    ) -> Vec<(ThreadId, Arc<AgentThread>)> {
        let mut out = Vec::new();
        let fg = agent.bound_session_id();
        for entry in self.streams.lock().await.values() {
            if !entry.is_live() {
                let sid = entry.sid();
                if fg != Some(sid) && !out.iter().any(|(s, _)| *s == sid) {
                    out.push((sid, Arc::clone(entry.thread())));
                }
            }
        }
        out
    }

    pub(crate) async fn open_stream(
        &self,
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        stream_id: u64,
        workspace: &str,
        sid_opt: Option<&str>,
    ) -> Result<(String, Event, Event), String> {
        if !agent.remote_config().share_workspaces {
            return Err("workspace sharing is disabled on this device".to_string());
        }
        let roots = shared_workspace_roots(agent);
        let requested_sid = match sid_opt.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(
                ThreadId::parse_str(s).map_err(|_| format!("invalid session_id format: {s}"))?,
            ),
            None => None,
        };

        // 优先尝试附加到 Desktop 当前存活的前台/后台会话，杜绝重复 AgentThread 双写 rollout。
        if let Some(sid) = requested_sid
            && let Some(live_thread) = find_live_thread(agent, sid)
        {
            let live_ws = live_thread.config().workspace.read().clone();
            let live_canon = std::fs::canonicalize(&live_ws).unwrap_or_else(|_| live_ws.clone());
            if !is_exact_shared_root(&live_canon, &roots) {
                return Err("session workspace is not shared on this device".to_string());
            }
            if !workspace.trim().is_empty() {
                let req_ws = resolve_exact_existing_dir(workspace).map_err(|(_, msg)| msg)?;
                if !crate::workspace::same_path(&req_ws, &live_canon) {
                    return Err("session does not belong to requested workspace".to_string());
                }
            }
            return self
                .attach_live_stream(agent, sidecar_tx, stream_id, sid, live_thread)
                .await;
        }

        let ws_path = require_shared_workspace(agent, workspace, false).map_err(|(_, msg)| msg)?;
        // 修复原因/依据：限制独立托管流并发上限，防止异常对端反复建链耗尽桌面宿主资源。
        const MAX_HOSTED_STREAMS: usize = 32;
        if self
            .streams
            .lock()
            .await
            .values()
            .filter(|e| !e.is_live())
            .count()
            >= MAX_HOSTED_STREAMS
        {
            return Err("too many concurrent hosted sessions (max 32)".to_string());
        }
        let sid = requested_sid.unwrap_or_default();
        // 修复原因/依据：新建会话尚无 rollout 记录，跳过 load_recovery_materials 避免无意义全树扫描。
        let (preload, initial_mode, hydrated, has_records, session_ws) = if requested_sid.is_some()
        {
            load_recovery_materials(agent, sid).await
        } else {
            (Vec::new(), None, None, false, None)
        };
        if has_records {
            verify_session_workspace_access(&roots, session_ws.as_deref(), Some(&ws_path))
                .map_err(|(_, msg)| msg)?;
        }
        let thread = crate::state::construct::hosted::construct_hosted_thread(
            agent,
            ws_path,
            sid,
            preload,
            initial_mode,
        )
        .map_err(|e| format!("construct hosted session failed: {e}"))?;
        if let Some(h) = hydrated {
            zhuye_core::SessionLedger::apply_hydrated_to_config(&h, thread.config(), false);
            *thread.config().pre_hydrated.lock() = Some(h);
        }

        const HOSTED_STREAM_CAP: usize = 1024;
        let mut rx = thread.subscribe_session_managed(HOSTED_STREAM_CAP);
        let tx_c = sidecar_tx.clone();
        let handle = tokio::spawn(async move {
            while let Some(item) = rx.recv().await {
                match item {
                    zhuye_core::SessionSubscriptionEvent::Event(ev) => {
                        let ev = *ev;
                        if is_turn_only_response(&ev) {
                            continue;
                        }
                        push_session_event(&tx_c, stream_id, ev);
                    }
                    zhuye_core::SessionSubscriptionEvent::Lagged(dropped) => {
                        let ev = Event {
                            id: EVENT_ID_NONE.to_string(),
                            seq: 0,
                            msg: EventMsg::Error(zhuye_protocol::ErrorEvent {
                                code: "stream_lagged".into(),
                                message: format!(
                                    "托管会话事件流落后，已丢弃 {dropped} 条事件，请重新拉取会话快照"
                                ),
                                details: None,
                            }),
                        };
                        push_session_event(&tx_c, stream_id, ev);
                    }
                }
            }
        });
        let forward_abort = handle.abort_handle();

        let (plugins_ev, session_ev) = configured_events(&thread, sid);
        let entry = Arc::new(StreamBacking::IsolatedHosted {
            sid,
            thread,
            forward_abort,
        });
        if let Some(old) = self.streams.lock().await.insert(stream_id, entry) {
            release_stream(&old);
        }
        Ok((sid.to_string(), plugins_ev, session_ev))
    }

    async fn attach_live_stream(
        &self,
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        stream_id: u64,
        sid: ThreadId,
        thread: Arc<AgentThread>,
    ) -> Result<(String, Event, Event), String> {
        let sid_str = sid.to_string();
        let mut scoped_rx = agent.inner.sessions.subscribe_scoped_events();
        let tx_c = sidecar_tx.clone();
        let handle = tokio::spawn(async move {
            loop {
                match scoped_rx.recv().await {
                    Ok(env) if env.session_id.as_deref() == Some(sid_str.as_str()) => {
                        push_session_event(&tx_c, stream_id, env.event);
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                        let ev = Event {
                            id: EVENT_ID_NONE.to_string(),
                            seq: 0,
                            msg: EventMsg::Error(zhuye_protocol::ErrorEvent {
                                code: "stream_lagged".into(),
                                message: format!(
                                    "实时事件流落后，已丢弃 {dropped} 条事件，请重新拉取会话快照"
                                ),
                                details: None,
                            }),
                        };
                        push_session_event(&tx_c, stream_id, ev);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        let forward_abort = handle.abort_handle();
        let (plugins_ev, session_ev) = configured_events(&thread, sid);
        let entry = Arc::new(StreamBacking::LiveAttached {
            sid,
            thread,
            forward_abort,
        });
        if let Some(old) = self.streams.lock().await.insert(stream_id, entry) {
            release_stream(&old);
        }
        Ok((sid.to_string(), plugins_ev, session_ev))
    }

    pub(crate) async fn submit_stream(
        &self,
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        stream_id: u64,
        submission: Submission,
    ) -> Result<(), String> {
        // 修复原因/依据：宿主侧每次提交复核共享与写权限开关，防止运行期撤销授权或 Sidecar 绕过。
        let cfg = agent.remote_config();
        if !cfg.share_workspaces {
            return Err("workspace sharing is disabled on this device".to_string());
        }
        if !cfg.allow_remote_write && !is_readonly_op(&submission.op) {
            return Err("remote write operations are disabled by peer".to_string());
        }
        let entry = self
            .streams
            .lock()
            .await
            .get(&stream_id)
            .cloned()
            .ok_or_else(|| format!("hosted stream not found: {stream_id}"))?;
        let is_shutdown = matches!(submission.op, Op::Shutdown);
        if entry.is_live() && is_shutdown {
            return Err("禁止从远程/移动端关闭桌面端活跃会话".to_string());
        }

        // 若从移动端向活跃会话投递 UserInput/Steer，先经 scoped_tx 广播回显事件以便 Desktop GUI 同步渲染气泡。
        if entry.is_live()
            && let Some(text) = extract_op_user_text(&submission.op)
        {
            let sid = entry.sid();
            let is_fg = agent.bound_session_id() == Some(sid);
            let is_steer = matches!(submission.op, Op::Steer { .. });
            let echo = Event::new(
                submission.id.clone(),
                EventMsg::Custom(CustomEvent {
                    kind: "zhuye.remote_user_input".to_string(),
                    payload: serde_json::json!({
                        "submission_id": submission.id,
                        "text": text,
                        "is_steer": is_steer,
                        "source": "mobile-web",
                    }),
                }),
            );
            agent.inner.sessions.observe_live_preview(sid, &echo);
            agent
                .inner
                .sessions
                .emit_scoped_thread_event(Some(sid), is_fg, echo);
        }

        let mut handle = entry.thread().submit(submission).await;
        if is_shutdown {
            if let Some(old) = self.streams.lock().await.remove(&stream_id) {
                release_stream(&old);
            }
            return Ok(());
        }

        let tx_c = sidecar_tx.clone();
        let live_sid = entry.is_live().then_some(entry.sid());
        let agent_c = agent.clone();
        agent.spawn_task(async move {
            while let Some(ev) = handle.next().await {
                if is_turn_only_response(&ev) {
                    push_session_event(&tx_c, stream_id, ev.clone());
                    if let Some(sid) = live_sid {
                        let is_fg = agent_c.bound_session_id() == Some(sid);
                        agent_c
                            .inner
                            .sessions
                            .emit_scoped_thread_event(Some(sid), is_fg, ev);
                    }
                }
            }
        });
        Ok(())
    }

    pub(crate) async fn close_stream(&self, stream_id: u64) {
        if let Some(entry) = self.streams.lock().await.remove(&stream_id) {
            release_stream(&entry);
        }
    }

    pub(crate) async fn shutdown_all(&self) {
        for (_, entry) in self.streams.lock().await.drain() {
            release_stream(&entry);
        }
    }
}

fn release_stream(entry: &StreamBacking) {
    match entry {
        StreamBacking::LiveAttached { forward_abort, .. } => forward_abort.abort(),
        StreamBacking::IsolatedHosted {
            thread,
            forward_abort,
            ..
        } => {
            forward_abort.abort();
            thread.cancel_token().cancel();
        }
    }
}

pub(crate) fn find_live_thread(agent: &MinimalAgent, sid: ThreadId) -> Option<Arc<AgentThread>> {
    if agent.bound_session_id() == Some(sid)
        && let Some(t) = agent.current_thread()
    {
        return Some(t);
    }
    agent.inner.sessions.find_background_thread(sid)
}

fn configured_events(thread: &Arc<AgentThread>, sid: ThreadId) -> (Event, Event) {
    let model = thread.config().current_model();
    let provider = model
        .split_once('/')
        .map_or_else(|| "unknown".to_string(), |(p, _)| p.to_string());
    let mut sc = thread.config().session_configured_event(model, provider);
    sc.session_id = sid;
    let plugins_ev = Event {
        id: EVENT_ID_NONE.to_string(),
        seq: 0,
        msg: EventMsg::PluginsConfigured(PluginsConfiguredEvent::default()),
    };
    let session_ev = Event {
        id: EVENT_ID_NONE.to_string(),
        seq: 1,
        msg: EventMsg::SessionConfigured(sc),
    };
    (plugins_ev, session_ev)
}

fn push_session_event(tx: &SidecarFrameTx, stream_id: u64, event: Event) {
    if let Ok(bytes) = encode_frame(&HostToRemoteMsg::Push {
        event: HostPushEvent::HostedSessionEvent {
            stream_id,
            event: Box::new(event),
        },
    }) && tx.try_send(bytes).is_err()
    {
        tracing::warn!(
            stream_id,
            "remote-host IPC 写队列已满或已关闭，丢弃会话事件帧"
        );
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
    bool,
    Option<String>,
) {
    if agent.inner.host_workspace.is_isolated() {
        return (Vec::new(), None, None, false, None);
    }
    let Some(base) = crate::session_replay::sessions_base() else {
        return (Vec::new(), None, None, false, None);
    };
    let Ok(records) = crate::session_replay::replay_session(&base, &sid).await else {
        return (Vec::new(), None, None, false, None);
    };
    if records.is_empty() {
        return (Vec::new(), None, None, false, None);
    }
    let session_ws = extract_session_meta_workspace(&records);
    let hydrated = zhuye_core::SessionLedger::hydrate_from_records(sid, &records);
    let initial_mode = records.iter().rev().find_map(|r| match r {
        RolloutRecord::PermissionModeChanged { to, .. } => Some(match to {
            PermissionMode::Bypass => PermissionMode::Prompt,
            other => *other,
        }),
        _ => None,
    });
    let preload = hydrated.initial_messages.clone();
    (preload, initial_mode, Some(hydrated), true, session_ws)
}
