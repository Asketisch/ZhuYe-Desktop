//! 远程设备接入（iOS daemon 配置 / Tailscale 探测 / SSH 远程开发会话 / 只读状态服务器）宿主服务。

pub use crate::domain::tailscale::TailscaleStatus;
use serde::Serialize;

use crate::error::{HostError, HostResult};
pub use crate::state::remote::RemoteHost;
pub use crate::state::{MinimalAgent, RemoteConfig};

/// 远程配置的脱敏快照（不外泄完整 auth_token，仅汇报就绪状态）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConfigSnapshot {
    pub host: String,
    pub port: u16,
    pub has_auth_token: bool,
    pub auto_connect: bool,
    pub endpoint: String,
    pub is_ready: bool,
}

impl From<&RemoteConfig> for RemoteConfigSnapshot {
    fn from(cfg: &RemoteConfig) -> Self {
        Self {
            host: cfg.host.clone(),
            port: cfg.port,
            has_auth_token: cfg.auth_token.as_deref().is_some_and(|t| !t.is_empty()),
            auto_connect: cfg.auto_connect,
            endpoint: cfg.endpoint(),
            is_ready: cfg.is_ready(),
        }
    }
}

/// 活跃 SSH 远程会话信息。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionInfo {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub is_foreground: bool,
}

/// 读取当前远程配置快照。
pub fn get_remote_config(agent: &MinimalAgent) -> RemoteConfigSnapshot {
    RemoteConfigSnapshot::from(&agent.remote_config())
}

/// 更新进程内远程配置并返回最新快照。
pub fn set_remote_config(agent: &MinimalAgent, cfg: RemoteConfig) -> RemoteConfigSnapshot {
    agent.set_remote_config(cfg);
    get_remote_config(agent)
}

/// 探测本机 Tailscale 运行状态。
pub async fn tailscale_detect() -> TailscaleStatus {
    crate::domain::tailscale::detect().await
}

/// 返回 Tailscale daemon 命令提示。
pub async fn tailscale_daemon_command() -> String {
    crate::domain::tailscale::daemon_command_preview().await
}

/// 列出已保存的 SSH 远程主机。
pub fn list_remote_hosts() -> Vec<RemoteHost> {
    crate::state::remote::load_hosts()
}

/// 新增或按名称覆盖保存一台远程主机。
pub fn save_remote_host(
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    let name = name.trim().to_string();
    let host = crate::state::remote::validate_ssh_target(&host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    if name.is_empty() {
        return Err(HostError {
            msg: "name 与 host 不能为空".into(),
        });
    }
    let clean_user = match user.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) {
        Some(u) => Some(
            crate::state::remote::validate_ssh_user(&u)
                .map_err(|msg| HostError { msg })?
                .to_string(),
        ),
        None => None,
    };
    let mut hosts = crate::state::remote::load_hosts();
    let entry = RemoteHost {
        name,
        host,
        port: port.unwrap_or(22),
        user: clean_user,
    };
    match hosts.iter_mut().find(|h| h.name == entry.name) {
        Some(slot) => *slot = entry,
        None => hosts.push(entry),
    }
    crate::state::remote::save_hosts(&hosts).map_err(HostError::from)?;
    Ok(hosts)
}

/// 移除指定远程主机。
pub fn remove_remote_host(name: &str) -> HostResult<Vec<RemoteHost>> {
    let mut hosts = crate::state::remote::load_hosts();
    hosts.retain(|h| h.name != name);
    crate::state::remote::save_hosts(&hosts).map_err(HostError::from)?;
    Ok(hosts)
}

/// 探测远端 SSH 连通性与 `zhuye --version`。
pub async fn test_remote_host(
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<String> {
    let valid_host = crate::state::remote::validate_ssh_target(&host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    let valid_user = match user.filter(|u| !u.trim().is_empty()) {
        Some(u) => Some(
            crate::state::remote::validate_ssh_user(&u)
                .map_err(|msg| HostError { msg })?
                .to_string(),
        ),
        None => None,
    };
    let entry = RemoteHost {
        name: "probe".into(),
        host: valid_host,
        port: port.unwrap_or(22),
        user: valid_user,
    };
    let mut argv = crate::state::remote::ssh_argv_for_probe(&entry);
    let bin = argv.remove(0);
    let out = tokio::process::Command::new(&bin)
        .args(&argv)
        .output()
        .await
        .map_err(|e| HostError {
            msg: crate::state::remote::spawn_error_message(&bin, e),
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(HostError {
            msg: format!(
                "远端不可达或 zhuye 未安装(退出码 {:?}): {}; 确认已配密钥且远端已装 zhuye CLI",
                out.status.code(),
                stderr.trim()
            ),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 在远端主机免 sudo 安装/引导 `zhuye` CLI。
pub async fn bootstrap_remote_host(agent: &MinimalAgent, host: &str) -> HostResult<String> {
    let entry = crate::state::remote::load_hosts()
        .into_iter()
        .find(|h| h.name == host)
        .ok_or_else(|| HostError {
            msg: format!("远程主机不存在: {host}"),
        })?;
    crate::state::remote::bootstrap::run(agent, &entry)
        .await
        .map_err(HostError::from)
}

/// 通过 SSH 连接远端 `zhuye serve`，返回会话 id。
pub async fn remote_connect(agent: &MinimalAgent, host: &str, cwd: &str) -> HostResult<String> {
    let entry = crate::state::remote::load_hosts()
        .into_iter()
        .find(|h| h.name == host)
        .ok_or_else(|| HostError {
            msg: format!("远程主机不存在: {host}"),
        })?;
    let cwd = cwd.trim();
    if cwd.is_empty() {
        return Err(HostError {
            msg: "远端工作目录不能为空".into(),
        });
    }
    crate::state::remote::connect(agent, &entry, cwd)
        .await
        .map_err(HostError::from)
}

/// 将指定远程会话设为前台会话。
pub async fn remote_bind(agent: &MinimalAgent, sid: &str) -> HostResult<()> {
    if !crate::state::remote::is_remote_session(agent, sid).await {
        return Err(HostError {
            msg: format!("远程会话不存在或已断开: {sid}"),
        });
    }
    crate::state::remote::set_foreground_remote(agent, Some(sid.to_string()));
    Ok(())
}

/// 断开远程会话。
pub async fn remote_disconnect(agent: &MinimalAgent, sid: &str) -> HostResult<()> {
    crate::state::remote::disconnect(agent, sid)
        .await
        .map_err(HostError::from)
}

/// 列出全部活跃远程会话。
pub async fn list_remote_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionInfo> {
    let foreground = crate::state::remote::foreground_remote(agent);
    crate::state::remote::active_sessions(agent)
        .await
        .into_iter()
        .map(|(sid, host, cwd)| RemoteSessionInfo {
            is_foreground: foreground.as_deref() == Some(sid.as_str()),
            sid,
            host,
            cwd,
        })
        .collect()
}

/// 启动只读 HTTP 状态服务器，返回监听端口。
pub async fn status_server_start(agent: &MinimalAgent, port: Option<u16>) -> HostResult<u16> {
    let token = agent.remote_config().auth_token;
    crate::status_server::start(agent.clone(), port.unwrap_or(4732), token)
        .await
        .map_err(|e| HostError {
            msg: format!("bind status server failed: {e}"),
        })
}

/// 停止只读状态服务器。
pub async fn status_server_stop() {
    crate::status_server::stop().await;
}

/// 查询只读状态服务器当前绑定端口。
pub fn status_server_state() -> Option<u16> {
    crate::status_server::running_port()
}

/// 获取状态服务器访问 URL 提示文案。
pub fn status_server_hint() -> String {
    crate::status_server::status_server_hint()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_snapshot_tracks_ready_and_endpoint() {
        let cfg = RemoteConfig {
            host: "mac.tailnet.ts.net".into(),
            port: 4732,
            auth_token: Some("tok".into()),
            auto_connect: true,
        };
        let snap = RemoteConfigSnapshot::from(&cfg);
        assert_eq!(snap.endpoint, "mac.tailnet.ts.net:4732");
        assert!(snap.is_ready);
        assert!(snap.has_auth_token);
    }
}
