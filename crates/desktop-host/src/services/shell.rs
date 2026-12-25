//! 常驻 Shell 命令执行与流式输出泵服务。

use std::sync::Arc;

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

/// 校验 SSH 主机参数，防止前置 `-` 触发选项注入或嵌入控制字符。
fn validate_ssh_host_arg(raw: &str) -> HostResult<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(HostError {
            msg: format!("非法的 SSH 主机标识: {raw}"),
        });
    }
    Ok(trimmed)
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
        let host = validate_ssh_host_arg(host)?.to_string();
        let id = format!("ssh-sh-{}", uuid::Uuid::new_v4());
        crate::remote_ext::register_shell_callback(agent, &id, Arc::clone(&on_chunk));
        let agent_c = agent.clone();
        let id_c = id.clone();
        let host_c = host.clone();
        let cmd_c = cmd.to_string();
        agent.spawn_task(async move {
            if let Err(err) = crate::remote_ext::call_sidecar(
                &agent_c,
                zhuye_remote_ipc::SidecarRequest::SshShellStart {
                    id: id_c.clone(),
                    host: host_c,
                    cmd: cmd_c,
                },
            )
            .await
            {
                crate::remote_ext::unregister_shell_callback(&agent_c, &id_c);
                on_chunk(ShellOutputChunk {
                    session_id: id_c.clone(),
                    stream: "error".into(),
                    data: err.msg,
                    seq: 1,
                });
                on_chunk(ShellOutputChunk {
                    session_id: id_c,
                    stream: "exit".into(),
                    data: String::new(),
                    seq: 2,
                });
            }
        });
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
    session: &Arc<crate::shell_sessions::ShellSession>,
    id: String,
    on_chunk: ShellOutputCallback,
) {
    let sequence = Arc::new(parking_lot::Mutex::new(0u64));
    let pool = agent.inner.clone();
    let session = session.clone();
    let mut rx = session.subscribe();
    agent.spawn_task(async move {
        loop {
            let _ = rx.borrow_and_update();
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
            if rx.changed().await.is_err() {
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
    } else if session_id.starts_with("ssh-sh-") {
        let res = crate::remote_ext::try_call_if_running(
            agent,
            zhuye_remote_ipc::SidecarRequest::SshShellKill {
                id: session_id.to_string(),
            },
        )
        .await;
        if res.is_none() {
            crate::remote_ext::unregister_shell_callback(agent, session_id);
        }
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
    fn validate_ssh_host_arg_拦截选项注入与空白() {
        assert_eq!(validate_ssh_host_arg("  mac-mini\t").unwrap(), "mac-mini");
        assert!(validate_ssh_host_arg("-oProxyCommand=evil").is_err());
        assert!(validate_ssh_host_arg("bad host").is_err());
        assert!(validate_ssh_host_arg("").is_err());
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
