//! 交互终端伪终端（PTY）会话池服务。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;

use crate::error::{HostError, HostResult};

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

static TERMINALS: LazyLock<Mutex<HashMap<String, Terminal>>> =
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

/// 启动一个新的交互 PTY 会话，工作目录设在 `workspace`，并通过 `on_event` 推送字节流与退出事件。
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
    let mut terminals = TERMINALS.lock().map_err(error)?;
    if terminals.contains_key(&id) {
        return Err(error("terminal id already exists"));
    }
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(error)?;
    let shell = if cfg!(windows) {
        powershell_or_default()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
    };
    let mut cmd = CommandBuilder::new(shell);
    cmd.cwd(workspace);
    cmd.env("TERM", "xterm-256color");
    if let Some(path) = crate::shell_env::effective_path() {
        cmd.env("PATH", path);
    }
    let child = pair.slave.spawn_command(cmd).map_err(error)?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(error)?;
    let writer = pair.master.take_writer().map_err(error)?;
    terminals.insert(
        id.clone(),
        Terminal {
            master: pair.master,
            writer,
            child,
        },
    );
    std::thread::spawn(move || {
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
    });
    Ok(())
}

/// 向指定 PTY 写入原始输入字节。
pub fn pty_write(id: &str, data: &[u8]) -> HostResult<()> {
    let mut terminals = TERMINALS.lock().map_err(error)?;
    let terminal = terminals
        .get_mut(id)
        .ok_or_else(|| error("terminal not found"))?;
    terminal.writer.write_all(data).map_err(error)
}

/// 调整 PTY 行列尺寸。
pub fn pty_resize(id: &str, cols: u16, rows: u16) -> HostResult<()> {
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
