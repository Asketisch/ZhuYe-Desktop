//! 入站 P2P `/v1/ws/session` 托管线程/实时附加与 `/v1/ws/pty` 本地终端池。
//!
//! 生命周期隔离原则：
//! - `LiveAttached`（命中 Desktop 当前前台/后台保活 `AgentThread`）：仅附加订阅与提交，
//!   WebSocket 断开或收到 `Op::Shutdown` 时绝不取消/销毁桌面端主会话；
//! - `IsolatedHosted`（历史或新建工作区独立线程）：完全独立于 GUI 前台，断开即关闭。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::sync::{Mutex, mpsc};
use zhuye_core::AgentThread;
use zhuye_protocol::{
    CustomEvent, EVENT_ID_NONE, Event, EventMsg, Op, PermissionMode, PluginsConfiguredEvent,
    RolloutRecord, Submission, ThreadId,
};
use zhuye_remote_ipc::{HostPushEvent, HostToRemoteMsg, encode_frame};

use super::live_preview::extract_op_user_text;
use super::local_http_rpc::resolve_exact_existing_dir;
use crate::domain::codec::{base64_decode, base64_encode};
use crate::state::MinimalAgent;

pub type SidecarFrameTx = mpsc::UnboundedSender<Vec<u8>>;

enum StreamBacking {
    LiveAttached {
        sid: ThreadId,
        thread: Arc<AgentThread>,
        forward_abort: tokio::task::AbortHandle,
    },
    IsolatedHosted {
        sid: ThreadId,
        thread: Arc<AgentThread>,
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
        let requested_sid = sid_opt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| ThreadId::parse_str(s).ok());

        // 优先尝试附加到 Desktop 当前存活的前台/后台会话，杜绝重复 AgentThread 双写 rollout。
        if let Some(sid) = requested_sid
            && let Some(live_thread) = find_live_thread(agent, sid)
        {
            return self
                .attach_live_stream(agent, sidecar_tx, stream_id, sid, live_thread)
                .await;
        }

        let ws_path = resolve_exact_existing_dir(workspace).map_err(|(_, msg)| msg)?;
        let sid = requested_sid.unwrap_or_default();
        let (preload, initial_mode, hydrated) = load_recovery_materials(agent, sid).await;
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

        let mut rx = thread.subscribe_session();
        let tx_c = sidecar_tx.clone();
        agent.spawn_task(async move {
            while let Some(ev) = rx.recv().await {
                if is_turn_only_response(&ev) {
                    continue;
                }
                push_session_event(&tx_c, stream_id, ev);
            }
        });

        let (plugins_ev, session_ev) = configured_events(&thread, sid);
        let entry = Arc::new(StreamBacking::IsolatedHosted { sid, thread });
        self.streams.lock().await.insert(stream_id, entry);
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
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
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
        self.streams.lock().await.insert(stream_id, entry);
        Ok((sid.to_string(), plugins_ev, session_ev))
    }

    pub(crate) async fn submit_stream(
        &self,
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        stream_id: u64,
        submission: Submission,
    ) -> Result<(), String> {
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
            entry.thread().cancel_token().cancel();
            self.streams.lock().await.remove(&stream_id);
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
        StreamBacking::IsolatedHosted { thread, .. } => thread.cancel_token().cancel(),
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
    }) {
        let _ = tx.send(bytes);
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

struct LocalPtySlot {
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

/// 入站 `/v1/ws/pty` 本地 PTY 托管池。
#[derive(Default)]
pub(crate) struct HostedPtyPool {
    slots: std::sync::Mutex<HashMap<String, LocalPtySlot>>,
}

impl HostedPtyPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn start(
        &self,
        sidecar_tx: &SidecarFrameTx,
        id: String,
        cwd: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        let dir = resolve_exact_existing_dir(cwd).map_err(|(_, msg)| msg)?;
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: rows.max(4),
                cols: cols.max(10),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("openpty failed: {e}"))?;
        let mut cmd = CommandBuilder::new(resolve_pty_shell());
        cmd.cwd(dir);
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("spawn shell failed: {e}"))?;
        drop(pair.slave);
        let master = pair.master;
        let mut reader = master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = master.take_writer().map_err(|e| e.to_string())?;
        self.slots.lock().map_err(|e| e.to_string())?.insert(
            id.clone(),
            LocalPtySlot {
                master,
                writer,
                child,
            },
        );

        let tx_c = sidecar_tx.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let frame = serde_json::json!({
                    "type": "output",
                    "data_b64": base64_encode(&buf[..n]),
                });
                push_pty_frame(&tx_c, &id, frame.to_string());
            }
            push_pty_frame(
                &tx_c,
                &id,
                serde_json::json!({ "type": "exit", "code": 0 }).to_string(),
            );
        });
        Ok(())
    }

    pub(crate) fn write(&self, id: &str, data_b64: &str) -> Result<(), String> {
        let bytes = base64_decode(data_b64).ok_or_else(|| "invalid pty base64".to_string())?;
        let mut map = self.slots.lock().map_err(|e| e.to_string())?;
        let slot = map.get_mut(id).ok_or_else(|| "pty not found".to_string())?;
        slot.writer.write_all(&bytes).map_err(|e| e.to_string())?;
        slot.writer.flush().map_err(|e| e.to_string())
    }

    pub(crate) fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let map = self.slots.lock().map_err(|e| e.to_string())?;
        let slot = map.get(id).ok_or_else(|| "pty not found".to_string())?;
        slot.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())
    }

    pub(crate) fn close(&self, id: &str) {
        if let Ok(mut map) = self.slots.lock()
            && let Some(mut slot) = map.remove(id)
        {
            let _ = slot.child.kill();
            let _ = slot.child.wait();
        }
    }

    pub(crate) fn shutdown_all(&self) {
        if let Ok(mut map) = self.slots.lock() {
            for (_, mut slot) in map.drain() {
                let _ = slot.child.kill();
                let _ = slot.child.wait();
            }
        }
    }
}

fn push_pty_frame(tx: &SidecarFrameTx, id: &str, frame_json: String) {
    if let Ok(bytes) = encode_frame(&HostToRemoteMsg::Push {
        event: HostPushEvent::HostedPtyEvent {
            id: id.to_string(),
            frame_json,
        },
    }) {
        let _ = tx.send(bytes);
    }
}

fn resolve_pty_shell() -> String {
    #[cfg(windows)]
    {
        if std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths)
                    .map(|dir| dir.join("pwsh.exe"))
                    .any(|p| p.is_file())
            })
            .unwrap_or(false)
        {
            return "pwsh.exe".to_string();
        }
        "powershell.exe".to_string()
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}
