//! 入站 `/v1/ws/pty` 本地 PTY 托管池（自 `hosted_pool.rs` 拆分以维持 ≤500 行预算）。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use zhuye_remote_ipc::{HostPushEvent, HostToRemoteMsg, encode_frame};

use super::hosted_pool::SidecarFrameTx;
use super::workspace_scope::require_shared_workspace;
use crate::domain::codec::{base64_decode, base64_encode};
use crate::state::MinimalAgent;

struct LocalPtySlot {
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

/// 入站 `/v1/ws/pty` 本地 PTY 托管池。
#[derive(Clone, Default)]
pub(crate) struct HostedPtyPool {
    slots: Arc<Mutex<HashMap<String, LocalPtySlot>>>,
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
        if self
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .contains_key(&id)
        {
            return Err(format!("pty id already exists: {id}"));
        }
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
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("spawn shell failed: {e}"))?;
        drop(pair.slave);
        let master = pair.master;
        let mut reader = match master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        };
        let writer = match master.take_writer() {
            Ok(w) => Arc::new(Mutex::new(w)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        };
        let writer_marker = Arc::clone(&writer);
        {
            let mut map = self.slots.lock().map_err(|e| e.to_string())?;
            if map.contains_key(&id) {
                drop(map);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("pty id already exists: {id}"));
            }
            map.insert(
                id.clone(),
                LocalPtySlot {
                    master,
                    writer,
                    child,
                },
            );
        }

        let tx_c = sidecar_tx.clone();
        let slots_c = Arc::clone(&self.slots);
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
            // 修复原因/依据：EOF 后按 writer 指针身份核对并移除槽位，再回收子进程获取真实退出码。
            let removed = slots_c.lock().ok().and_then(|mut map| {
                if map
                    .get(&id)
                    .is_some_and(|s| Arc::ptr_eq(&s.writer, &writer_marker))
                {
                    map.remove(&id)
                } else {
                    None
                }
            });
            let code = match removed {
                Some(mut slot) => slot
                    .child
                    .wait()
                    .ok()
                    .and_then(|st| i32::try_from(st.exit_code()).ok())
                    .unwrap_or(-1),
                None => 0,
            };
            push_pty_frame_reliable(
                &tx_c,
                &id,
                serde_json::json!({ "type": "exit", "code": code }).to_string(),
            );
        });
        Ok(())
    }

    pub(crate) fn write(
        &self,
        agent: &MinimalAgent,
        id: &str,
        data_b64: &str,
    ) -> Result<(), String> {
        ensure_remote_pty_write_enabled(agent)?;
        let bytes = base64_decode(data_b64).ok_or_else(|| "invalid pty base64".to_string())?;
        // 先在短锁内克隆 writer 句柄并释放 slots 锁，避免阻塞 write_all/flush 冻结全局池。
        let writer = {
            let map = self.slots.lock().map_err(|e| e.to_string())?;
            let slot = map.get(id).ok_or_else(|| "pty not found".to_string())?;
            Arc::clone(&slot.writer)
        };
        let mut w = writer.lock().map_err(|e| e.to_string())?;
        w.write_all(&bytes).map_err(|e| e.to_string())?;
        w.flush().map_err(|e| e.to_string())
    }

    pub(crate) fn resize(
        &self,
        agent: &MinimalAgent,
        id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), String> {
        ensure_remote_pty_write_enabled(agent)?;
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
        let removed = self.slots.lock().ok().and_then(|mut map| map.remove(id));
        if let Some(mut slot) = removed {
            let _ = slot.child.kill();
            let _ = slot.child.wait();
        }
    }

    pub(crate) fn shutdown_all(&self) {
        let drained: Vec<_> = self
            .slots
            .lock()
            .ok()
            .map(|mut map| map.drain().map(|(_, s)| s).collect())
            .unwrap_or_default();
        for mut slot in drained {
            let _ = slot.child.kill();
            let _ = slot.child.wait();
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

fn push_pty_frame_reliable(tx: &SidecarFrameTx, id: &str, frame_json: String) {
    // 修复原因/依据：EOF exit 帧运行在独立 OS 线程，使用 blocking_send 确保不被高频输出挤掉。
    if let Ok(bytes) = encode_frame(&HostToRemoteMsg::Push {
        event: HostPushEvent::HostedPtyEvent {
            id: id.to_string(),
            frame_json,
        },
    }) && tx.blocking_send(bytes).is_err()
    {
        tracing::warn!(id, "remote-host IPC 写队列已关闭，无法投递托管 PTY 退出帧");
    }
}

fn ensure_remote_pty_write_enabled(agent: &MinimalAgent) -> Result<(), String> {
    let cfg = agent.remote_config();
    // 修复原因/依据：运行中若用户关闭共享或远程可写开关，write/resize 必须立即拒绝，防止存量 PTY 绕过策略继续执行命令。
    if !cfg.share_workspaces {
        return Err("workspace sharing is disabled on this device".to_string());
    }
    if !cfg.allow_remote_write {
        return Err("remote write operations are disabled by peer".to_string());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_and_resize_recheck_share_and_remote_write_flags() {
        let agent = MinimalAgent::new_empty_isolated();
        let pool = HostedPtyPool::new();

        let mut cfg = agent.remote_config();
        cfg.share_workspaces = false;
        cfg.allow_remote_write = true;
        agent.set_remote_config(cfg.clone());
        assert!(
            pool.write(&agent, "p1", "YQ==")
                .unwrap_err()
                .contains("sharing is disabled")
        );
        assert!(
            pool.resize(&agent, "p1", 80, 24)
                .unwrap_err()
                .contains("sharing is disabled")
        );

        cfg.share_workspaces = true;
        cfg.allow_remote_write = false;
        agent.set_remote_config(cfg);
        assert!(
            pool.write(&agent, "p1", "YQ==")
                .unwrap_err()
                .contains("write operations are disabled")
        );
        assert!(
            pool.resize(&agent, "p1", 80, 24)
                .unwrap_err()
                .contains("write operations are disabled")
        );
    }
}
