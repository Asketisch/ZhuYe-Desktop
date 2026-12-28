//! 交互终端伪终端（PTY）会话池服务。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use tokio::sync::mpsc::{Sender, channel};
use zhuye_remote_ipc::SidecarRequest;

use crate::domain::codec::base64_encode;
use crate::error::{HostError, HostResult};
use crate::remote_ext;
use crate::state::MinimalAgent;

const REMOTE_PTY_REQ_CAP: usize = 256;

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

struct RemotePtyEntry {
    agent: MinimalAgent,
    tx: Sender<SidecarRequest>,
}

static TERMINALS: LazyLock<Mutex<HashMap<String, Terminal>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static REMOTE_PTYS: LazyLock<Mutex<HashMap<String, RemotePtyEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// PTY 输出或退出事件。
#[derive(Clone, Debug, Serialize)]
pub enum PtyEvent {
    Output { id: String, data: Vec<u8> },
    Exit { id: String },
}

fn error(e: impl std::fmt::Display) -> HostError {
    HostError { msg: e.to_string() }
}

#[cfg(windows)]
fn powershell_or_default() -> String {
    let has_pwsh = std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("pwsh.exe"))
                .any(|p| p.is_file())
        })
        .unwrap_or(false);
    if has_pwsh {
        return "pwsh.exe".into();
    }
    "powershell.exe".into()
}

#[cfg(not(windows))]
fn powershell_or_default() -> String {
    unreachable!("powershell_or_default 仅在 Windows 分支调用")
}

/// 启动一个新的本地交互 PTY 会话，工作目录设在 `workspace`，并通过 `on_event` 推送字节流与退出事件。
pub fn pty_start<F>(
    workspace: &Path,
    id: String,
    cols: u16,
    rows: u16,
    on_event: F,
) -> HostResult<()>
where
    F: Fn(PtyEvent) + Send + Sync + 'static,
{
    let shell = if cfg!(windows) {
        powershell_or_default()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    };
    let mut cmd = CommandBuilder::new(shell);
    cmd.cwd(workspace);
    spawn_pty_cmd(cmd, id, cols, rows, on_event)
}

/// 为当前激活的前台远程会话启动交互式终端（通过 `remote-connect` Sidecar 代理 Tailscale WS 与 SSH PTY）。
pub async fn pty_start_foreground_remote<F>(
    agent: &MinimalAgent,
    id: String,
    cols: u16,
    rows: u16,
    on_event: F,
) -> HostResult<()>
where
    F: Fn(PtyEvent) + Send + Sync + 'static,
{
    let Some(target) = crate::state::remote::foreground_remote_target_kind(agent).await else {
        return Err(error("当前未绑定活跃远程会话或工作区"));
    };
    let (tx, mut rx) = channel::<SidecarRequest>(REMOTE_PTY_REQ_CAP);
    // 修复原因/依据：在 .await 前原子校验双表并预占 REMOTE_PTYS 槽位，避免并发撞 ID 或早到 Exit 引发任务泄漏。
    {
        let terminals = TERMINALS.lock().map_err(error)?;
        let mut remote = REMOTE_PTYS.lock().map_err(error)?;
        if terminals.contains_key(&id) || remote.contains_key(&id) {
            return Err(error("terminal id already exists"));
        }
        remote.insert(
            id.clone(),
            RemotePtyEntry {
                agent: agent.clone(),
                tx,
            },
        );
    }

    let cb = std::sync::Arc::new(move |ev: PtyEvent| {
        if let PtyEvent::Exit { ref id } = ev
            && let Ok(mut guard) = REMOTE_PTYS.lock()
        {
            guard.remove(id);
        }
        on_event(ev);
    });
    remote_ext::register_pty_callback(agent, &id, cb);

    if let Err(err) = remote_ext::call_sidecar(
        agent,
        SidecarRequest::PtyStart {
            host_key: target.host_key,
            cwd: target.cwd,
            id: id.clone(),
            cols,
            rows,
        },
    )
    .await
    {
        remote_ext::unregister_pty_callback(agent, &id);
        if let Ok(mut remote) = REMOTE_PTYS.lock() {
            remote.remove(&id);
        }
        return Err(err);
    }

    // 若远端在 PtyStart 返回前已发 Exit 移除了预占项，则不再拉起转发任务。
    let still_active = REMOTE_PTYS
        .lock()
        .is_ok_and(|remote| remote.contains_key(&id));
    if !still_active {
        return Ok(());
    }
    let agent_c = agent.clone();
    agent.spawn_task(async move {
        while let Some(req) = rx.recv().await {
            let is_close = matches!(req, SidecarRequest::PtyClose { .. });
            let _ = remote_ext::try_call_if_running(&agent_c, req).await;
            if is_close {
                break;
            }
        }
    });
    Ok(())
}

fn spawn_pty_cmd<F>(
    mut cmd: CommandBuilder,
    id: String,
    cols: u16,
    rows: u16,
    on_event: F,
) -> HostResult<()>
where
    F: Fn(PtyEvent) + Send + Sync + 'static,
{
    let mut terminals = TERMINALS.lock().map_err(error)?;
    {
        let remote = REMOTE_PTYS.lock().map_err(error)?;
        if terminals.contains_key(&id) || remote.contains_key(&id) {
            return Err(error("terminal id already exists"));
        }
    }
    const MAX_LOCAL_PTYS: usize = 16;
    if terminals.len() >= MAX_LOCAL_PTYS {
        return Err(error("本地终端数量已达上限（16），请先关闭闲置终端"));
    }
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(error)?;
    cmd.env("TERM", "xterm-256color");
    if let Some(path) = crate::shell_env::effective_path() {
        cmd.env("PATH", path);
    }
    let mut child = pair.slave.spawn_command(cmd).map_err(error)?;
    drop(pair.slave);
    // 修复原因/依据：clone_reader / take_writer 失败时必须回收已拉起的子进程，避免遗留孤儿 shell。
    let mut reader = match pair.master.try_clone_reader() {
        Ok(r) => r,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error(e));
        }
    };
    let writer = match pair.master.take_writer() {
        Ok(w) => Arc::new(Mutex::new(w)),
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error(e));
        }
    };
    terminals.insert(
        id.clone(),
        Terminal {
            master: pair.master,
            writer,
            child,
        },
    );
    drop(terminals);
    std::thread::Builder::new()
        .name(format!("zhuye-pty-{}", &id[..id.len().min(12)]))
        .spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => on_event(PtyEvent::Output {
                        id: id.clone(),
                        data: buffer[..n].to_vec(),
                    }),
                }
            }
            if let Ok(mut guard) = TERMINALS.lock() {
                guard.remove(&id);
            }
            on_event(PtyEvent::Exit { id });
        })
        .map_err(error)?;
    Ok(())
}

/// 向指定 PTY 写入原始输入字节。
pub fn pty_write(id: &str, data: &[u8]) -> HostResult<()> {
    if let Some(tx) = remote_pty_sender(id) {
        tx.try_send(SidecarRequest::PtyWrite {
            id: id.to_string(),
            data_b64: base64_encode(data),
        })
        .map_err(|e| match e {
            tokio::sync::mpsc::error::TrySendError::Full(_) => error("远程终端发送队列已满"),
            tokio::sync::mpsc::error::TrySendError::Closed(_) => error("远程终端发送通道已关闭"),
        })?;
        return Ok(());
    }
    let writer = {
        let terminals = TERMINALS.lock().map_err(error)?;
        let terminal = terminals
            .get(id)
            .ok_or_else(|| error("terminal not found"))?;
        Arc::clone(&terminal.writer)
    };
    let mut w = writer.lock().map_err(error)?;
    w.write_all(data).map_err(error)
}

/// 调整 PTY 行列尺寸。
pub fn pty_resize(id: &str, cols: u16, rows: u16) -> HostResult<()> {
    if let Some(tx) = remote_pty_sender(id) {
        tx.try_send(SidecarRequest::PtyResize {
            id: id.to_string(),
            cols,
            rows,
        })
        .map_err(|e| match e {
            tokio::sync::mpsc::error::TrySendError::Full(_) => error("远程终端调整尺寸队列已满"),
            tokio::sync::mpsc::error::TrySendError::Closed(_) => {
                error("远程终端调整尺寸通道已关闭")
            }
        })?;
        return Ok(());
    }
    let terminals = TERMINALS.lock().map_err(error)?;
    let terminal = terminals
        .get(id)
        .ok_or_else(|| error("terminal not found"))?;
    terminal
        .master
        .resize(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(error)
}

/// 关闭 PTY 并终止子进程。
pub fn pty_close(id: &str) -> HostResult<()> {
    if let Some(entry) = REMOTE_PTYS.lock().ok().and_then(|mut g| g.remove(id)) {
        remote_ext::unregister_pty_callback(&entry.agent, id);
        let id_owned = id.to_string();
        if entry
            .tx
            .try_send(SidecarRequest::PtyClose {
                id: id_owned.clone(),
            })
            .is_err()
        {
            let agent = entry.agent.clone();
            entry.agent.spawn_task(async move {
                let _ = remote_ext::try_call_if_running(
                    &agent,
                    SidecarRequest::PtyClose { id: id_owned },
                )
                .await;
            });
        }
        return Ok(());
    }
    let terminal = TERMINALS.lock().map_err(error)?.remove(id);
    if let Some(mut terminal) = terminal {
        let _ = terminal.child.kill();
        // 异步等待子进程回收，避免关闭标签卡顿 UI/宿主调度线程。
        std::thread::Builder::new()
            .name("zhuye-pty-reap".to_string())
            .spawn(move || {
                let _ = terminal.child.wait();
                drop(terminal);
            })
            .ok();
    }
    Ok(())
}

fn remote_pty_sender(id: &str) -> Option<Sender<SidecarRequest>> {
    REMOTE_PTYS.lock().ok()?.get(id).map(|e| e.tx.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pty_start_foreground_remote_without_target_returns_err() {
        let agent = MinimalAgent::new_empty_isolated();
        let err = pty_start_foreground_remote(&agent, "pty-none".into(), 80, 24, |_| {})
            .await
            .expect_err("未绑定远程目标应返回错误");
        assert!(err.msg.contains("未绑定"));
    }
}
