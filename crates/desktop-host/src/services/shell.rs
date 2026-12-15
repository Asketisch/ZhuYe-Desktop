//! 常驻 Shell 命令执行与流式输出泵服务。

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// `run_shell` 返回的 shell 会话元数据。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellSession {
    pub id: String,
    pub command: String,
    pub cwd: String,
}

/// shell 流式输出分片。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellOutputChunk {
    pub session_id: String,
    /// 取值 `"stdout" | "stderr" | "exit" | "error"`。
    pub stream: String,
    pub data: String,
    pub seq: u64,
}

pub type ShellOutputCallback = Arc<dyn Fn(ShellOutputChunk) + Send + Sync>;

fn emit_chunk(
    on_chunk: &ShellOutputCallback,
    sequence: &parking_lot::Mutex<u64>,
    mut chunk: ShellOutputChunk,
) {
    let mut current = sequence.lock();
    *current = current.saturating_add(1);
    chunk.seq = *current;
    on_chunk(chunk);
}

fn emit_lines(
    on_chunk: &ShellOutputCallback,
    sequence: &parking_lot::Mutex<u64>,
    session_id: &str,
    stream: &str,
    buffer: &str,
) {
    for line in buffer.lines() {
        emit_chunk(
            on_chunk,
            sequence,
            ShellOutputChunk {
                session_id: session_id.to_string(),
                stream: stream.to_string(),
                data: line.to_string(),
                seq: 0,
            },
        );
    }
}

/// 剥掉上游退出监视写入 stdout 末尾的 `[exit N]` 标记行，避免重复显示。
pub fn strip_exit_marker(buffer: &str) -> &str {
    let trimmed = buffer.trim_end_matches(['\n', '\r']);
    match trimmed.rsplit_once('\n') {
        Some((head, last)) if last.starts_with("[exit ") && last.ends_with(']') => head,
        _ if trimmed.starts_with("[exit ") && trimmed.ends_with(']') => "",
        _ => trimmed,
    }
}

/// SSH 远端执行参数拼装（禁用交互提示并限制连接超时，复用跨平台 ssh 探测）。
pub fn ssh_argv(host: &str, cmd: &str) -> Vec<String> {
    let bin = crate::state::remote::transport::resolve_ssh_tool("ssh", None);
    let mut argv = vec![
        bin,
        "-o".to_string(),
        "BatchMode=yes".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ];
    if let Some(kh) = crate::state::remote::transport::known_hosts_path() {
        argv.push("-o".to_string());
        argv.push(crate::state::remote::transport::format_ssh_path_option(
            "UserKnownHostsFile",
            &kh.display().to_string(),
        ));
    }
    argv.push(host.trim().to_string());
    argv.push(cmd.to_string());
    argv
}

/// 启动本地或 SSH 远端 shell 命令，通过 `on_chunk` 持续推送逐行输出与退出状态。
pub fn run_shell(
    agent: &MinimalAgent,
    cmd: &str,
    ssh_host: Option<&str>,
    on_chunk: ShellOutputCallback,
) -> HostResult<ShellSession> {
    let workdir = agent.workspace();
    if let Some(host) = ssh_host.filter(|h| !h.trim().is_empty()) {
        let host =
            crate::state::remote::validate_ssh_target(host).map_err(|msg| HostError { msg })?;
        let argv = ssh_argv(host, cmd);
        let session = agent
            .inner
            .shell_sessions
            .run(argv, &workdir, false)
            .map_err(|e| HostError {
                msg: format!("ssh spawn failed: {e}"),
            })?;
        let id = session.id.clone();
        spawn_output_pump(agent, &session, id.clone(), on_chunk);
        return Ok(ShellSession {
            id,
            command: cmd.to_string(),
            cwd: format!("ssh:{host}"),
        });
    }
    let cwd = workdir.display().to_string();

    let argv = if cfg!(windows) {
        windows_shell_argv(cmd)
    } else {
        let shell = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/sh"
        };
        vec![shell.to_string(), "-lc".into(), cmd.to_string()]
    };

    let session = agent
        .inner
        .shell_sessions
        .run(argv, &workdir, false)
        .map_err(|e| HostError {
            msg: format!("spawn failed: {e}"),
        })?;
    let id = session.id.clone();
    spawn_output_pump(agent, &session, id.clone(), on_chunk);

    Ok(ShellSession {
        id,
        command: cmd.to_string(),
        cwd,
    })
}

fn spawn_output_pump(
    agent: &MinimalAgent,
    session: &Arc<zhuye_shell::ShellSession>,
    id: String,
    on_chunk: ShellOutputCallback,
) {
    let sequence = Arc::new(parking_lot::Mutex::new(0u64));
    let pool = agent.inner.clone();
    let session = session.clone();
    agent.spawn_task(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let (delta, exited) = session.read_delta();
            let stdout = if exited {
                strip_exit_marker(&delta.stdout)
            } else {
                delta.stdout.as_str()
            };
            emit_lines(&on_chunk, &sequence, &id, "stdout", stdout);
            emit_lines(&on_chunk, &sequence, &id, "stderr", &delta.stderr);
            if exited {
                let data = match delta.exit_code {
                    Some(code) if code >= 0 => code.to_string(),
                    _ => "killed".into(),
                };
                emit_chunk(
                    &on_chunk,
                    &sequence,
                    ShellOutputChunk {
                        session_id: id.clone(),
                        stream: "exit".into(),
                        data,
                        seq: 0,
                    },
                );
                let _ = pool.shell_sessions.remove(&id).await;
                break;
            }
        }
    });
}

fn windows_shell_argv(cmd: &str) -> Vec<String> {
    for candidate in [
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files (x86)\Git\bin\bash.exe",
        r"C:\Program Files\Git\usr\bin\bash.exe",
    ] {
        if std::path::Path::new(candidate).is_file() {
            return vec![candidate.to_string(), "-lc".into(), cmd.to_string()];
        }
    }
    let find_exe = |name: &str| -> Option<std::path::PathBuf> {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(name))
                .find(|p| p.is_file())
        })
    };
    if let Some(bash) = find_exe("bash.exe") {
        return vec![
            bash.to_string_lossy().into_owned(),
            "-lc".into(),
            cmd.to_string(),
        ];
    }
    for ps in ["pwsh.exe", "powershell.exe"] {
        if let Some(exe) = find_exe(ps) {
            return vec![
                exe.to_string_lossy().into_owned(),
                "-NoProfile".into(),
                "-Command".into(),
                cmd.to_string(),
            ];
        }
    }
    let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
    vec![comspec, "/C".into(), cmd.to_string()]
}

/// 按 id 终止运行中的 shell 会话。
pub async fn kill_shell(agent: &MinimalAgent, session_id: &str) {
    if let Some(session) = agent.inner.shell_sessions.get(session_id) {
        session.kill().await;
    }
}

/// 列出当前活动的 shell 会话 id。
pub fn list_shell_sessions(agent: &MinimalAgent) -> Vec<String> {
    agent.inner.shell_sessions.list()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn exit_marker_is_stripped_from_stdout_tail() {
        assert_eq!(
            strip_exit_marker("line1\nline2\n[exit 0]\n"),
            "line1\nline2"
        );
        assert_eq!(strip_exit_marker("only\n"), "only");
        assert_eq!(strip_exit_marker("[exit 137]\n"), "");
    }

    #[test]
    fn literal_exit_like_output_is_kept_unless_it_is_the_marker() {
        assert_eq!(strip_exit_marker("[exit 0]\nmore\n"), "[exit 0]\nmore");
    }

    #[test]
    fn ssh_argv_含免交互与超时选项且顺序稳定() {
        let argv = ssh_argv("mac-mini", "uptime");
        assert!(argv[0].ends_with("ssh") || argv[0].ends_with("ssh.exe"));
        assert_eq!(
            &argv[1..5],
            &["-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]
        );
        let tail = &argv[argv.len() - 2..];
        assert_eq!(tail, &["mac-mini", "uptime"]);
        if let Some(kh) = crate::state::remote::transport::known_hosts_path() {
            let expected = format!("UserKnownHostsFile={}", kh.display());
            assert!(argv.windows(2).any(|w| w[0] == "-o" && w[1] == expected));
        }
    }

    #[test]
    fn ssh_argv_容忍host前后空白() {
        let argv = ssh_argv("  mac-mini\t", "uptime");
        assert_eq!(argv[argv.len() - 2], "mac-mini");
    }

    #[test]
    fn ssh_argv_命令整体作为单参数() {
        let argv = ssh_argv("h", "git status --short");
        assert_eq!(argv[argv.len() - 1], "git status --short");
        assert_eq!(argv[argv.len() - 2], "h");
    }

    proptest::proptest! {
        #[test]
        fn appended_marker_line_strips_exactly(
            body in any::<String>(),
            code in 0u32..=u32::MAX,
        ) {
            let with_marker = format!("{body}\n[exit {code}]\n");
            prop_assert_eq!(strip_exit_marker(&with_marker), body);
        }

        #[test]
        fn arbitrary_output_does_not_panic(buffer in any::<String>()) {
            let _ = strip_exit_marker(&buffer);
        }
    }
}
