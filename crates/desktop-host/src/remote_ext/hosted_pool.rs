//! 入站 P2P `/v1/ws/session` 托管线程与 `/v1/ws/pty` 本地终端池（不干扰本机 GUI 前台）。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use tokio::sync::{Mutex, mpsc};
use zhuye_core::AgentThread;
use zhuye_protocol::{
    EVENT_ID_NONE, Event, EventMsg, Op, PermissionMode, PluginsConfiguredEvent, RolloutRecord,
    Submission, ThreadId,
};
use zhuye_remote_ipc::{HostPushEvent, HostToRemoteMsg, encode_frame};

use super::local_http_rpc::resolve_exact_existing_dir;
use crate::domain::codec::base64_decode;
use crate::domain::codec::base64_encode;
use crate::state::MinimalAgent;

pub type SidecarFrameTx = mpsc::UnboundedSender<Vec<u8>>;

struct HostedStreamEntry {
    sid: ThreadId,
    thread: Arc<AgentThread>,
}

/// Sidecar 入站 P2P 会话托管池。
#[derive(Default)]
pub(crate) struct HostedSessionPool {
    streams: Mutex<HashMap<u64, Arc<HostedStreamEntry>>>,
}

impl HostedSessionPool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) async fn open_stream(
        &self,
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        stream_id: u64,
        workspace: &str,
        sid_opt: Option<&str>,
    ) -> Result<(String, Event, Event), String> {
        let ws_path = resolve_exact_existing_dir(workspace).map_err(|(_, msg)| msg)?;
        let sid = sid_opt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| ThreadId::parse_str(s).ok())
            .unwrap_or_default();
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

        let entry = Arc::new(HostedStreamEntry { sid, thread });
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
        let mut handle = entry.thread.submit(submission).await;
        if is_shutdown {
            entry.thread.cancel_token().cancel();
            self.streams.lock().await.remove(&stream_id);
            return Ok(());
        }
        let tx_c = sidecar_tx.clone();
        agent.spawn_task(async move {
            while let Some(ev) = handle.next().await {
                if is_turn_only_response(&ev) {
                    push_session_event(&tx_c, stream_id, ev);
                }
            }
        });
        let _ = entry.sid;
        Ok(())
    }

    pub(crate) async fn close_stream(&self, stream_id: u64) {
        if let Some(entry) = self.streams.lock().await.remove(&stream_id) {
            entry.thread.cancel_token().cancel();
        }
    }

    pub(crate) async fn shutdown_all(&self) {
        for (_, entry) in self.streams.lock().await.drain() {
            entry.thread.cancel_token().cancel();
        }
    }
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
        let _ = PathBuf::new();
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}
