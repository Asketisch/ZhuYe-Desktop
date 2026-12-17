//! 远程设备接入（iOS daemon 配置 / Tailscale 探测 / SSH 远程开发会话 / 只读状态服务器）宿主服务。

pub use crate::domain::tailscale::{TailscalePeerDevice, TailscaleStatus, TailscaleUserProfile};
use serde::Serialize;

use crate::error::{HostError, HostResult};
pub use crate::state::remote::{RemoteConnectStage, RemoteHost};
pub use crate::state::{MinimalAgent, RemoteConfig, TailscaleTrustMode};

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
    pub share_workspaces: bool,
    pub auto_start_daemon: bool,
    pub trust_mode: TailscaleTrustMode,
    pub allow_remote_write: bool,
    pub local_cli_pin_submodule: bool,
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
            share_workspaces: cfg.share_workspaces,
            auto_start_daemon: cfg.auto_start_daemon,
            trust_mode: cfg.trust_mode,
            allow_remote_write: cfg.allow_remote_write,
            local_cli_pin_submodule: cfg.local_cli_pin_submodule,
        }
    }
}

/// 活跃或断线可恢复 SSH 远程会话信息。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionInfo {
    pub sid: String,
    pub host: String,
    pub cwd: String,
    pub is_foreground: bool,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disconnect_reason: Option<String>,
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

/// 新增或按名称覆盖保存一台远程主机（仅密钥模式）。
pub fn save_remote_host(
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    save_remote_host_with_password(name, host, port, user, None)
}

/// 新增或更新远程主机；传入非空密码时加密保存至 `zhuye-secrets`（`None` 时保留既有密钥标志或无密码）。
pub fn save_remote_host_with_password(
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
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
    let existing = hosts.iter().find(|h| h.name == name).cloned();
    let existing_has_pw = existing.as_ref().is_some_and(|h| h.has_password);
    let clean_pw = password
        .as_deref()
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let has_password = if let Some(pw) = clean_pw {
        crate::state::remote::askpass::store_ssh_password(&name, pw).map_err(HostError::from)?;
        true
    } else {
        existing_has_pw
    };
    let entry = RemoteHost {
        name,
        host,
        port: port.unwrap_or(22),
        user: clean_user,
        has_password,
        sync_local_models: existing.as_ref().is_none_or(|h| h.sync_local_models),
        default_cwd: existing.as_ref().and_then(|h| h.default_cwd.clone()),
        ssh_bin: existing.as_ref().and_then(|h| h.ssh_bin.clone()),
        auto_upgrade_cli: existing.as_ref().is_none_or(|h| h.auto_upgrade_cli),
        bootstrap_strategy: existing
            .as_ref()
            .map(|h| h.bootstrap_strategy)
            .unwrap_or_default(),
    };
    match hosts.iter_mut().find(|h| h.name == entry.name) {
        Some(slot) => *slot = entry,
        None => hosts.push(entry),
    }
    crate::state::remote::save_hosts(&hosts).map_err(HostError::from)?;
    Ok(hosts)
}

/// 完整保存或更新远程主机配置（包含自动升级开关与 bootstrap 策略）。
pub fn save_remote_host_full(
    mut entry: RemoteHost,
    password: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    entry.name = entry.name.trim().to_string();
    entry.host = crate::state::remote::validate_ssh_target(&entry.host)
        .map_err(|msg| HostError { msg })?
        .to_string();
    if entry.name.is_empty() {
        return Err(HostError {
            msg: "name 与 host 不能为空".into(),
        });
    }
    entry.user = match entry
        .user
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
    {
        Some(u) => Some(
            crate::state::remote::validate_ssh_user(&u)
                .map_err(|msg| HostError { msg })?
                .to_string(),
        ),
        None => None,
    };
    let mut hosts = crate::state::remote::load_hosts();
    let existing_has_pw = hosts
        .iter()
        .find(|h| h.name == entry.name)
        .is_some_and(|h| h.has_password);
    let clean_pw = password
        .as_deref()
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    entry.has_password = if let Some(pw) = clean_pw {
        crate::state::remote::askpass::store_ssh_password(&entry.name, pw)
            .map_err(HostError::from)?;
        true
    } else {
        existing_has_pw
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
    crate::state::remote::askpass::delete_ssh_password(name);
    Ok(hosts)
}

/// 探测远端 SSH 连通性与 `zhuye --version`。
pub async fn test_remote_host(
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<String> {
    test_remote_host_with_password(None, host, port, user, None).await
}

fn resolve_effective_password(
    host_name: Option<&str>,
    has_password: bool,
    explicit: Option<String>,
) -> Option<String> {
    if let Some(pw) = explicit.filter(|s| !s.trim_end_matches(['\r', '\n']).is_empty()) {
        return Some(pw);
    }
    if has_password && let Some(name) = host_name {
        return crate::state::remote::askpass::load_ssh_password(name);
    }
    None
}

/// 同 [`test_remote_host`]，支持显式或从加密密库读取已保存 SSH 密码。
pub async fn test_remote_host_with_password(
    host_name: Option<String>,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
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
    let saved_entry = host_name.as_deref().and_then(|n| {
        crate::state::remote::load_hosts()
            .into_iter()
            .find(|h| h.name == n)
    });
    let saved_has_pw = saved_entry.as_ref().is_some_and(|h| h.has_password);
    let effective_pw = resolve_effective_password(host_name.as_deref(), saved_has_pw, password);
    let entry = RemoteHost {
        name: host_name.unwrap_or_else(|| "probe".into()),
        host: valid_host,
        port: port.unwrap_or(22),
        user: valid_user,
        has_password: effective_pw.is_some(),
        sync_local_models: saved_entry.as_ref().is_none_or(|h| h.sync_local_models),
        default_cwd: saved_entry.as_ref().and_then(|h| h.default_cwd.clone()),
        ssh_bin: saved_entry.as_ref().and_then(|h| h.ssh_bin.clone()),
        auto_upgrade_cli: saved_entry.as_ref().is_none_or(|h| h.auto_upgrade_cli),
        bootstrap_strategy: saved_entry
            .as_ref()
            .map(|h| h.bootstrap_strategy)
            .unwrap_or_default(),
    };
    crate::state::remote::probe_host_with_password(&entry, effective_pw.as_deref())
        .await
        .map_err(HostError::from)
}

/// 在远端主机免 sudo 安装/引导 `zhuye` CLI。
pub async fn bootstrap_remote_host(agent: &MinimalAgent, host: &str) -> HostResult<String> {
    bootstrap_remote_host_with_password(agent, host, None).await
}

/// 同 [`bootstrap_remote_host`]，支持可选显式或已保存 SSH 密码。
pub async fn bootstrap_remote_host_with_password(
    agent: &MinimalAgent,
    host: &str,
    password: Option<String>,
) -> HostResult<String> {
    bootstrap_remote_host_with_progress(agent, host, password, None).await
}

/// 同 [`bootstrap_remote_host_with_password`]，支持推送安装阶段进度（含桌面端中继切换）。
pub async fn bootstrap_remote_host_with_progress(
    agent: &MinimalAgent,
    host: &str,
    password: Option<String>,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    let entry = crate::state::remote::load_hosts()
        .into_iter()
        .find(|h| h.name == host)
        .ok_or_else(|| HostError {
            msg: format!("远程主机不存在: {host}"),
        })?;
    let effective_pw = resolve_effective_password(Some(&entry.name), entry.has_password, password);
    crate::state::remote::bootstrap::run_with_password_and_progress(
        agent,
        &entry,
        effective_pw.as_deref(),
        progress_tx,
    )
    .await
    .map_err(HostError::from)
}

/// 通过 SSH 连接远端 `zhuye serve`，返回会话 id（缺失 `zhuye` 时自动经 `gh-proxy.com` 安装）。
pub async fn remote_connect(agent: &MinimalAgent, host: &str, cwd: &str) -> HostResult<String> {
    remote_connect_with_password(agent, host, cwd, None).await
}

/// 同 [`remote_connect`]，支持可选显式或已保存 SSH 密码（空目录自动解析远端 `$HOME`）。
pub async fn remote_connect_with_password(
    agent: &MinimalAgent,
    host: &str,
    cwd: &str,
    password: Option<String>,
) -> HostResult<String> {
    remote_connect_with_progress(agent, host, cwd, password, None).await
}

/// 同 [`remote_connect_with_password`]，支持接收自动安装、配置同步与服务启动阶段进度（同时兼容 `ts:<node_id>` Tailscale P2P）。
pub async fn remote_connect_with_progress(
    agent: &MinimalAgent,
    host: &str,
    cwd: &str,
    password: Option<String>,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    if crate::state::parse_tailscale_peer_key(host).is_some() {
        let endpoint = crate::state::tailscale_remote::resolve_endpoint(agent, host)
            .await
            .ok_or_else(|| HostError {
                msg: format!("Tailscale 节点端点未找到或已离线: {host}"),
            })?;
        return crate::state::tailscale_remote::connect_or_resume_with_progress(
            agent,
            &endpoint,
            cwd.trim(),
            None,
            progress_tx,
        )
        .await
        .map_err(HostError::from);
    }
    let entry = crate::state::remote::load_hosts()
        .into_iter()
        .find(|h| h.name == host)
        .ok_or_else(|| HostError {
            msg: format!("远程主机不存在: {host}"),
        })?;
    let effective_pw = resolve_effective_password(Some(&entry.name), entry.has_password, password);
    crate::state::remote::connect_or_resume_with_progress(
        agent,
        &entry,
        cwd.trim(),
        effective_pw.as_deref(),
        None,
        progress_tx,
    )
    .await
    .map_err(HostError::from)
}

/// 将指定远程会话设为前台会话。
pub async fn remote_bind(agent: &MinimalAgent, sid: &str) -> HostResult<()> {
    if !crate::state::remote::is_remote_session(agent, sid).await {
        return Err(HostError {
            msg: format!("远程会话不存在或已销毁: {sid}"),
        });
    }
    crate::state::remote::bind_foreground_remote(agent, sid).await;
    Ok(())
}

/// 清除当前远程前台绑定（返回首页或新建本地会话时调用）。
pub fn clear_foreground_remote(agent: &MinimalAgent) {
    crate::state::remote::set_foreground_remote(agent, None);
}

/// 断开并移除远程会话。
pub async fn remote_disconnect(agent: &MinimalAgent, sid: &str) -> HostResult<()> {
    crate::state::remote::disconnect(agent, sid)
        .await
        .map_err(HostError::from)
}

/// 列出全部已知远程会话（含活跃与断线可恢复会话）。
pub async fn list_remote_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionInfo> {
    let foreground = crate::state::remote::foreground_remote(agent);
    crate::state::remote::active_sessions(agent)
        .await
        .into_iter()
        .map(|rec| RemoteSessionInfo {
            is_foreground: foreground.as_deref() == Some(rec.sid.as_str()),
            sid: rec.sid,
            host: rec.host,
            cwd: rec.cwd,
            connected: rec.connected,
            disconnect_reason: rec.disconnect_reason,
        })
        .collect()
}

/// 启动 HTTP / Tailscale P2P 服务，返回实际绑定端口。
pub async fn status_server_start(agent: &MinimalAgent, port: Option<u16>) -> HostResult<u16> {
    let cfg = agent.remote_config();
    let effective_port = port.unwrap_or_else(|| if cfg.port == 0 { 4732 } else { cfg.port });
    crate::status_server::start(agent.clone(), effective_port, cfg.auth_token)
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
            ..Default::default()
        };
        let snap = RemoteConfigSnapshot::from(&cfg);
        assert_eq!(snap.endpoint, "mac.tailnet.ts.net:4732");
        assert!(snap.is_ready);
        assert!(snap.has_auth_token);
    }
}
