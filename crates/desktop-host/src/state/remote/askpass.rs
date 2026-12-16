//! SSH 密码认证临时 `SSH_ASKPASS` 守护、密库存储与多行握手辅助。
//!
//! 约束：
//! - 密码原文绝不写入 `remote-hosts.json` 或 CLI 参数（避免 `ps` 泄漏），仅存 `zhuye-secrets`
//!   AES-256-GCM 密库；
//! - `AskpassGuard` 仅在子进程启动与握手期持有 `0700` 临时脚本（从环境变量读取密码），
//!   随 Drop 立即销毁临时目录与内存缓冲区。

use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout};
use zhuye_protocol::{Event, EventMsg};
use zhuye_secrets::SecretStore;

const SSH_PASS_PREFIX: &str = "remote-ssh-pass:";
const ASKPASS_SECRET_ENV: &str = "ZHUYE_SSH_ASKPASS_SECRET";

fn secret_key(host_name: &str) -> String {
    format!("{SSH_PASS_PREFIX}{}", host_name.trim())
}

/// 将指定主机的 SSH 密码加密写入 `zhuye-secrets`（空字符串视为删除）。
pub fn store_ssh_password(host_name: &str, password: &str) -> Result<(), String> {
    let trimmed_pw = password.trim_end_matches(['\r', '\n']);
    let store = SecretStore::open(zhuye_config::default_secrets_dir())
        .map_err(|e| format!("打开安全密钥库失败: {e}"))?;
    let key = secret_key(host_name);
    if trimmed_pw.is_empty() {
        let _ = store.delete(&key);
        return Ok(());
    }
    store
        .set(&key, trimmed_pw)
        .map_err(|e| format!("写入 SSH 密钥失败: {e}"))
}

/// 从 `zhuye-secrets` 读取已加密保存的 SSH 密码。
pub fn load_ssh_password(host_name: &str) -> Option<String> {
    let store = SecretStore::open(zhuye_config::default_secrets_dir()).ok()?;
    store.get(&secret_key(host_name)).ok().flatten()
}

/// 删除指定主机的已保存 SSH 密码（best-effort）。
pub fn delete_ssh_password(host_name: &str) {
    if let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir()) {
        let _ = store.delete(&secret_key(host_name));
    }
}

/// 临时 `SSH_ASKPASS` 辅助程序守护（Unix 持 `0700` 临时脚本，Windows 指向独立纯 Rust `zhuye-ssh-askpass.exe`；Drop 清零口令）。
pub struct AskpassGuard {
    _dir: Option<tempfile::TempDir>,
    script_path: PathBuf,
    secret: String,
    use_self_fallback: bool,
}

#[cfg(windows)]
fn resolve_windows_askpass_exe() -> Result<(PathBuf, bool), String> {
    if let Some(env_bin) = std::env::var_os("ZHUYE_SSH_ASKPASS_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env_bin);
        if p.is_file() {
            return Ok((p, false));
        }
    }
    if let Ok(cur) = std::env::current_exe() {
        let candidates = [
            cur.parent().map(|d| d.join("zhuye-ssh-askpass.exe")),
            cur.parent()
                .and_then(|d| d.parent())
                .map(|d| d.join("zhuye-ssh-askpass.exe")),
        ];
        for cand in candidates.into_iter().flatten() {
            if cand.is_file() {
                return Ok((cand, false));
            }
        }
        if cur
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("zhuye-desktop.exe") || n.starts_with("ZhuYe"))
        {
            return Ok((cur, true));
        }
    }
    if let Some(compiled) = option_env!("CARGO_BIN_EXE_zhuye-ssh-askpass") {
        let p = PathBuf::from(compiled);
        if p.is_file() {
            return Ok((p, false));
        }
    }
    Err("Windows 下未找到 SSH 密码辅助程序 zhuye-ssh-askpass.exe，请使用安装包重装或设 ZHUYE_SSH_ASKPASS_BIN".to_string())
}

impl AskpassGuard {
    /// 创建受权限保护的跨平台 `SSH_ASKPASS` 守护。
    pub fn new(password: &str) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let (script_path, use_self_fallback) = resolve_windows_askpass_exe()?;
            Ok(Self {
                _dir: None,
                script_path,
                secret: password.to_string(),
                use_self_fallback,
            })
        }
        #[cfg(not(windows))]
        {
            let dir = tempfile::Builder::new()
                .prefix("zhuye-askpass-")
                .tempdir()
                .map_err(|e| format!("创建临时 askpass 目录失败: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| format!("设置临时目录权限失败: {e}"))?;
            }
            let script_path = {
                #[cfg(unix)]
                use std::os::unix::fs::PermissionsExt;
                let p = dir.path().join("askpass.sh");
                std::fs::write(
                    &p,
                    format!("#!/bin/sh\nprintf '%s\\n' \"${ASKPASS_SECRET_ENV}\"\n"),
                )
                .map_err(|e| format!("写入 askpass 脚本失败: {e}"))?;
                #[cfg(unix)]
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700))
                    .map_err(|e| format!("设置 askpass 权限失败: {e}"))?;
                p
            };
            Ok(Self {
                _dir: Some(dir),
                script_path,
                secret: password.to_string(),
                use_self_fallback: false,
            })
        }
    }

    /// 导出 OpenSSH 非交互 `SSH_ASKPASS_REQUIRE=force` 环境变量键值对（供普通 `Command` 与 `portable_pty::CommandBuilder` 复用）。
    pub(crate) fn env_pairs(&self) -> Vec<(&'static str, std::ffi::OsString)> {
        let mut pairs = vec![
            ("SSH_ASKPASS", self.script_path.as_os_str().to_os_string()),
            ("SSH_ASKPASS_REQUIRE", std::ffi::OsString::from("force")),
            ("DISPLAY", std::ffi::OsString::from("zhuye-ssh:0")),
            (ASKPASS_SECRET_ENV, std::ffi::OsString::from(&self.secret)),
        ];
        if self.use_self_fallback {
            pairs.push(("ZHUYE_ASKPASS_SELF", std::ffi::OsString::from("1")));
        }
        pairs
    }

    /// 注入 OpenSSH 非交互 `SSH_ASKPASS_REQUIRE=force` 环境变量。
    pub fn apply_to(&self, cmd: &mut tokio::process::Command) {
        for (k, v) in self.env_pairs() {
            cmd.env(k, v);
        }
    }
}

impl Drop for AskpassGuard {
    fn drop(&mut self) {
        self.secret.clear();
    }
}

async fn read_eof_stderr(stderr: &mut Option<ChildStderr>) -> String {
    let Some(mut err) = stderr.take() else {
        return String::new();
    };
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        err.read_to_end(&mut buf),
    )
    .await;
    String::from_utf8_lossy(&buf).trim().to_string()
}

/// 读取远端 `zhuye serve` 握手输出，兼容先发 `PluginsConfigured` / 空白行再发 `SessionConfigured`。
pub async fn read_handshake_session_id(
    reader: &mut BufReader<ChildStdout>,
    stderr: &mut Option<ChildStderr>,
    timeout: std::time::Duration,
) -> Result<(String, Vec<Event>), String> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut pre_events = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        let n = tokio::time::timeout_at(deadline, reader.read_line(&mut line))
            .await
            .map_err(|_| {
                "握手超时:远端 serve 未在时限内报告会话(检查密码/密钥、网络或 zhuye 是否已安装)"
                    .to_string()
            })?
            .map_err(|e| format!("读取握手失败: {e}"))?;
        if n == 0 {
            let err_msg = read_eof_stderr(stderr).await;
            return if err_msg.is_empty() {
                Err("远端 serve 提前退出(无握手输出)".to_string())
            } else {
                Err(format!("SSH/远端 serve 提前退出: {err_msg}"))
            };
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Event>(trimmed) else {
            tracing::debug!(target: "zhuye_remote", "忽略握手前非 Event 行: {trimmed:.120}");
            continue;
        };
        match &event.msg {
            EventMsg::SessionConfigured(configured) => {
                let sid = configured.session_id.to_string();
                pre_events.push(event);
                return Ok((sid, pre_events));
            }
            EventMsg::Error(e) => {
                return Err(format!("远端 serve 报错: {}", e.message));
            }
            _ => {
                pre_events.push(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[tokio::test]
    async fn askpass_guard_creates_executes_special_chars_and_cleans_up() {
        let tricky = "p@&|<>\"^%!$ 'quoted'";
        let guard = AskpassGuard::new(tricky).expect("askpass guard");
        let path = guard.script_path.clone();
        assert!(path.is_file(), "askpass 脚本应已写入临时目录");
        let body = std::fs::read_to_string(&path).expect("read askpass");
        assert!(
            !body.contains(tricky),
            "askpass 脚本磁盘正文不得包含明文密码"
        );
        let mut cmd = tokio::process::Command::new(&path);
        guard.apply_to(&mut cmd);
        let out = cmd.output().await.expect("execute askpass.sh");
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']),
            tricky,
            "askpass.sh 不得破坏含 shell 元字符的密码"
        );
        drop(guard);
        assert!(!path.exists(), "Drop 后临时脚本应立即被删除");
    }

    #[test]
    fn handshake_event_order_parses_plugins_configured_before_session_configured() {
        let ev1 = serde_json::to_string(&Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            EventMsg::PluginsConfigured(zhuye_protocol::PluginsConfiguredEvent::default()),
        ))
        .unwrap();
        let sid = zhuye_protocol::ThreadId::new();
        let ev2 = serde_json::to_string(&Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            EventMsg::SessionConfigured(zhuye_protocol::SessionConfiguredEvent {
                session_id: sid,
                model: "m".into(),
                provider: "p".into(),
                approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                context_window_size: None,
                protocol_version: 0,
                capabilities: Vec::new(),
            }),
        ))
        .unwrap();
        let parsed1: Event = serde_json::from_str(&ev1).unwrap();
        let parsed2: Event = serde_json::from_str(&ev2).unwrap();
        assert!(matches!(parsed1.msg, EventMsg::PluginsConfigured(_)));
        assert!(matches!(parsed2.msg, EventMsg::SessionConfigured(ref c) if c.session_id == sid));
    }

    // 握手桩依赖 POSIX `sh`（Windows runner 的 pwsh 步骤 PATH 上无 `sh.exe`），仅 Unix 运行
    #[cfg(unix)]
    #[tokio::test]
    async fn read_handshake_collects_pre_events_and_skips_banner() {
        let sid = zhuye_protocol::ThreadId::new();
        let ev1 = serde_json::to_string(&Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            EventMsg::PluginsConfigured(zhuye_protocol::PluginsConfiguredEvent::default()),
        ))
        .unwrap();
        let ev2 = serde_json::to_string(&Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            EventMsg::SessionConfigured(zhuye_protocol::SessionConfiguredEvent {
                session_id: sid,
                model: "m".into(),
                provider: "p".into(),
                approval_policy: zhuye_protocol::ApprovalPolicy::Auto,
                sandbox_policy: zhuye_protocol::SandboxPolicy::WorkspaceOnly,
                context_window_size: None,
                protocol_version: 0,
                capabilities: Vec::new(),
            }),
        ))
        .unwrap();
        let script = format!("printf '%s\\n%s\\n\\n%s\\n' 'MOTD banner' '{ev1}' '{ev2}'; sleep 1");
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", &script])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn dummy handshake stdout");
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take();
        let mut reader = BufReader::new(stdout);

        let (got_sid, pre_events) =
            read_handshake_session_id(&mut reader, &mut stderr, std::time::Duration::from_secs(3))
                .await
                .expect("handshake should succeed");
        let _ = child.kill().await;

        assert_eq!(got_sid, sid.to_string());
        assert_eq!(pre_events.len(), 2);
        assert!(matches!(pre_events[0].msg, EventMsg::PluginsConfigured(_)));
        assert!(matches!(pre_events[1].msg, EventMsg::SessionConfigured(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn read_handshake_surfaces_stderr_on_early_eof() {
        let mut child = tokio::process::Command::new("sh")
            .args([
                "-c",
                "printf 'Permission denied (publickey,password).\\n' >&2; exit 255",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn failing ssh");
        let stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take();
        let mut reader = BufReader::new(stdout);

        let err =
            read_handshake_session_id(&mut reader, &mut stderr, std::time::Duration::from_secs(3))
                .await
                .expect_err("early EOF should fail");
        let _ = child.wait().await;
        assert!(
            err.contains("Permission denied"),
            "错误应透传 stderr 诊断: {err}"
        );
    }
}
