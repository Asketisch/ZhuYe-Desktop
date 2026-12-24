//! 入站 `/v1/ws/pty` 本地 PTY 托管池（自 `hosted_pool.rs` 拆分以维持 ≤500 行预算）。

use std::collections::HashMap;
use std::io::{Read, Write};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use zhuye_remote_ipc::{HostPushEvent, HostToRemoteMsg, encode_frame};

use super::hosted_pool::SidecarFrameTx;
use super::workspace_scope::require_shared_workspace;
use crate::domain::codec::{base64_decode, base64_encode};
use crate::state::MinimalAgent;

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
        agent: &MinimalAgent,
        sidecar_tx: &SidecarFrameTx,
        id: String,
        cwd: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        // 宿主侧二次校验共享工作区与可写开关，避免仅依赖 Sidecar 鉴权形成单点绕过。
        let dir = require_shared_workspace(agent, cwd, true).map_err(|(_, msg)| msg)?;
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
    }) && tx.try_send(bytes).is_err()
    {
        tracing::warn!(
            id,
            "remote-host IPC 写队列已满或已关闭，丢弃托管 PTY 输出帧"
        );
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
