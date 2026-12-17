//! 交互终端伪终端（PTY）会话池服务。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;
use crate::state::remote::RemoteHost;
use crate::state::remote::askpass::AskpassGuard;
use crate::state::remote::transport::{
    format_ssh_path_option, resolve_ssh_tool, sh_quote, validate_ssh_target, validate_ssh_user,
};

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    _askpass: Option<AskpassGuard>,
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
    spawn_pty_cmd(cmd, id, cols, rows, None, on_event)
}

/// 组装远程 SSH 交互终端 PTY 的 CLI 参数列表（供执行与单测共用）。
pub(crate) fn build_remote_pty_argv(
    host: &RemoteHost,
    use_password: bool,
    remote_cwd: &str,
    known_hosts_file: Option<&str>,
) -> Result<Vec<String>, String> {
    validate_ssh_target(&host.host)?;
    if let Some(ref user) = host.user {
        validate_ssh_user(user)?;
    }
    let bin = resolve_ssh_tool("ssh", host.ssh_bin.as_deref());
    let mut argv = vec![bin, "-tt".to_string()];
    if use_password {
        argv.extend([
            "-o".into(),
            "NumberOfPasswordPrompts=1".into(),
            "-o".into(),
            "PreferredAuthentications=publickey,keyboard-interactive,password".into(),
        ]);
    }
    argv.extend(["-o".into(), "ConnectTimeout=10".into()]);
    if let Some(kh) = known_hosts_file {
        argv.extend([
            "-o".into(),
            "StrictHostKeyChecking=yes".into(),
            "-o".into(),
            format_ssh_path_option("UserKnownHostsFile", kh),
        ]);
    }
    if host.port != 22 {
        argv.push("-p".into());
        argv.push(host.port.to_string());
    }
    let target = match &host.user {
        Some(user) => format!("{user}@{}", host.host),
        None => host.host.clone(),
    };
    argv.push(target);
    let cwd = remote_cwd.trim();
    if !cwd.is_empty() {
        if cwd.chars().any(|c| matches!(c, '\0' | '\n' | '\r')) {
            return Err("远端工作目录包含非法控制字符".into());
        }
        let quoted_cwd = sh_quote(cwd);
        let script = format!(
            "cd -- {quoted_cwd} 2>/dev/null || printf 'warning: cannot enter %s\\n' {quoted_cwd} >&2; exec \"${{SHELL:-/bin/sh}}\" -l"
        );
        argv.push("--".into());
        argv.push("sh".into());
        argv.push("-lc".into());
        argv.push(sh_quote(&script));
    }
    Ok(argv)
}

/// 构造远程 SSH 交互终端 PTY 的 `CommandBuilder` 与密码守护（由 UI/服务启动交互终端）。
pub fn build_remote_pty_command(
    host: &RemoteHost,
    password: Option<&str>,
    remote_cwd: &str,
    known_hosts_file: Option<&str>,
) -> Result<(CommandBuilder, Option<AskpassGuard>), String> {
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let argv = build_remote_pty_argv(host, clean_pw.is_some(), remote_cwd, known_hosts_file)?;
    let mut cmd = CommandBuilder::new(&argv[0]);
    for arg in &argv[1..] {
        cmd.arg(arg);
    }
    let guard = if let Some(pw) = clean_pw {
        let g = AskpassGuard::new(pw)?;
        for (k, v) in g.env_pairs() {
            cmd.env(k, v);
        }
        Some(g)
    } else {
        None
    };
    Ok((cmd, guard))
}

/// 为当前激活的前台远程会话启动交互式终端（支持 Tailscale WebSocket PTY 与 SSH PTY）。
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
    match target {
        crate::state::RemoteTarget::TailscalePeer { endpoint, cwd } => {
            crate::services::tailscale_pty::start_ws_pty(
                agent, &endpoint, &cwd, id, cols, rows, on_event,
            )
            .await
        }
        crate::state::RemoteTarget::Ssh {
            host,
            password,
            cwd,
        } => {
            let kh = crate::state::remote::known_hosts::ensure_host_trusted_for_cli(&host)
                .await
                .map_err(HostError::from)?;
            let (cmd, guard) =
                build_remote_pty_command(&host, password.as_deref(), &cwd, kh.as_deref())
                    .map_err(error)?;
            spawn_pty_cmd(cmd, id, cols, rows, guard, on_event)
        }
    }
}

fn spawn_pty_cmd<F>(
    mut cmd: CommandBuilder,
    id: String,
    cols: u16,
    rows: u16,
    askpass: Option<AskpassGuard>,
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
            _askpass: askpass,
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
    if let Some(res) = crate::services::tailscale_pty::try_write(id, data) {
        return res;
    }
    let mut terminals = TERMINALS.lock().map_err(error)?;
    let terminal = terminals
        .get_mut(id)
        .ok_or_else(|| error("terminal not found"))?;
    terminal.writer.write_all(data).map_err(error)
}

/// 调整 PTY 行列尺寸。
pub fn pty_resize(id: &str, cols: u16, rows: u16) -> HostResult<()> {
    if let Some(res) = crate::services::tailscale_pty::try_resize(id, cols, rows) {
        return res;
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
    if crate::services::tailscale_pty::try_close(id) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_pty_argv_quotes_cwd_and_forces_tty() {
        let host = RemoteHost {
            name: "box".into(),
            host: "dev.internal".into(),
            port: 2222,
            user: Some("alice".into()),
            ..Default::default()
        };
        let argv = build_remote_pty_argv(&host, true, "/srv/my repo", Some("/tmp/kh")).unwrap();
        assert_eq!(argv[1], "-tt");
        assert!(argv.windows(2).any(|w| w == ["-p", "2222"]));
        assert!(argv.contains(&"alice@dev.internal".to_string()));
        let cmd_idx = argv.iter().position(|a| a == "-lc").unwrap();
        let script = &argv[cmd_idx + 1];
        assert!(
            script.contains("/srv/my repo"),
            "应包含目标工作区路径: {script}"
        );
        assert!(
            script.contains("exec"),
            "应 exec 启动远端交互 shell: {script}"
        );

        let bad_host = RemoteHost {
            host: "-oProxyCommand=evil".into(),
            ..Default::default()
        };
        assert!(build_remote_pty_argv(&bad_host, false, "", None).is_err());
    }
}
