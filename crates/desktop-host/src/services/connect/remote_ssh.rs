//! SSH 远程主机管理、指纹核验/信任、目录浏览、CLI 引导、历史会话枚举与 `--resume` 恢复。
//!
//! 全部经由 `remote_ext::call_sidecar` 委派至 `zhuye-remote-host` Sidecar 执行。

use tokio::sync::mpsc::UnboundedSender;
pub use zhuye_remote_ipc::{
    HostKeyCheckOutcome, HostKeyFingerprint, RemoteConnectStage, RemoteDirBrowseListing,
    RemoteDirEntry, RemoteHistorySession, RemoteHost, SidecarRequest, SidecarResponse,
};

use super::remote::{call_with_progress, resolve_tailscale_endpoint, tailscale_resume_session};
use crate::error::{HostError, HostResult};
use crate::remote_ext;
use crate::state::MinimalAgent;

/// 列出已保存的 SSH 远程主机（未安装/未启用扩展时直接返回空列表，不强拉 Sidecar）。
pub async fn list_remote_hosts(agent: &MinimalAgent) -> HostResult<Vec<RemoteHost>> {
    if !remote_ext::is_remote_extension_ready(agent) {
        return Ok(Vec::new());
    }
    match remote_ext::call_sidecar(agent, SidecarRequest::SshListHosts).await? {
        SidecarResponse::Hosts(hosts) => Ok(hosts),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshListHosts 响应".into(),
        }),
    }
}

/// 新增或按名称覆盖保存一台远程主机（仅密钥模式）。
pub async fn save_remote_host(
    agent: &MinimalAgent,
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    save_remote_host_with_password(agent, name, host, port, user, None).await
}

/// 新增或更新远程主机并可选更新密库密码。
pub async fn save_remote_host_with_password(
    agent: &MinimalAgent,
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    let entry = RemoteHost {
        name,
        host,
        port: port.unwrap_or(22),
        user,
        ..Default::default()
    };
    call_save_host(agent, entry, password, true).await
}

/// 更新已保存主机的扩展配置（模型同步开关 / 默认工作目录 / 自定义 ssh 路径）。
#[allow(clippy::too_many_arguments)]
pub async fn save_remote_host_options(
    agent: &MinimalAgent,
    name: String,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
    sync_local_models: bool,
    default_cwd: Option<String>,
    ssh_bin: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    let entry = RemoteHost {
        name,
        host,
        port: port.unwrap_or(22),
        user,
        sync_local_models,
        default_cwd,
        ssh_bin,
        ..Default::default()
    };
    call_save_host(agent, entry, password, true).await
}

/// 完整保存或更新远程主机配置（包含自动升级开关与 bootstrap 策略）。
pub async fn save_remote_host_full(
    agent: &MinimalAgent,
    entry: RemoteHost,
    password: Option<String>,
) -> HostResult<Vec<RemoteHost>> {
    call_save_host(agent, entry, password, false).await
}

async fn call_save_host(
    agent: &MinimalAgent,
    entry: RemoteHost,
    password: Option<String>,
    preserve_existing_secret: bool,
) -> HostResult<Vec<RemoteHost>> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshSaveHost {
            entry,
            password,
            preserve_existing_secret,
        },
    )
    .await?
    {
        SidecarResponse::Hosts(hosts) => Ok(hosts),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshSaveHost 响应".into(),
        }),
    }
}

/// 移除指定远程主机并清理密钥。
pub async fn remove_remote_host(agent: &MinimalAgent, name: &str) -> HostResult<Vec<RemoteHost>> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshRemoveHost {
            name: name.to_string(),
        },
    )
    .await?
    {
        SidecarResponse::Hosts(hosts) => Ok(hosts),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshRemoveHost 响应".into(),
        }),
    }
}

/// 预检目标主机在 `known_hosts` 中的公钥信任状态。
pub async fn inspect_remote_host_key(
    agent: &MinimalAgent,
    host_name: Option<String>,
    host: String,
    port: Option<u16>,
    ssh_bin: Option<String>,
) -> HostResult<HostKeyCheckOutcome> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshInspectHostKey {
            host_name,
            host,
            port,
            ssh_bin,
        },
    )
    .await?
    {
        SidecarResponse::HostKeyCheck(out) => Ok(out),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshInspectHostKey 响应".into(),
        }),
    }
}

/// 将用户确认后的 SSH 主机公钥行原子写入 `known_hosts`。
pub async fn trust_remote_host_key(
    agent: &MinimalAgent,
    host: String,
    port: Option<u16>,
    raw_lines: Vec<String>,
) -> HostResult<String> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshTrustHostKey {
            host,
            port,
            raw_lines,
        },
    )
    .await?
    {
        SidecarResponse::String(s) => Ok(s),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshTrustHostKey 响应".into(),
        }),
    }
}

/// 探测远端 SSH 连通性与 `zhuye --version`。
pub async fn test_remote_host(
    agent: &MinimalAgent,
    host: String,
    port: Option<u16>,
    user: Option<String>,
) -> HostResult<String> {
    test_remote_host_with_password(agent, None, host, port, user, None).await
}

pub async fn test_remote_host_with_password(
    agent: &MinimalAgent,
    host_name: Option<String>,
    host: String,
    port: Option<u16>,
    user: Option<String>,
    password: Option<String>,
) -> HostResult<String> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshTestHost {
            host_name,
            host,
            port,
            user,
            password,
        },
    )
    .await?
    {
        SidecarResponse::String(s) => Ok(s),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshTestHost 响应".into(),
        }),
    }
}

/// 浏览已保存 SSH 主机上的任意目录与子目录列表。
pub async fn browse_remote_dirs(
    agent: &MinimalAgent,
    host_name: &str,
    path: Option<String>,
    password: Option<String>,
) -> HostResult<RemoteDirBrowseListing> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshBrowseDirs {
            host_name: host_name.to_string(),
            path,
            password,
        },
    )
    .await?
    {
        SidecarResponse::DirListing(l) => Ok(l),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshBrowseDirs 响应".into(),
        }),
    }
}

/// 更新已保存远程主机的 `default_cwd`。
pub async fn update_remote_host_default_cwd(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<()> {
    let _ = remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshUpdateDefaultCwd {
            host_name: host_name.to_string(),
            cwd: cwd.to_string(),
        },
    )
    .await?;
    Ok(())
}

/// 远端引导安装 `zhuye` CLI（支持进度与自动中继切换）。
pub async fn bootstrap_remote_host(agent: &MinimalAgent, host: &str) -> HostResult<String> {
    bootstrap_remote_host_with_password(agent, host, None).await
}

pub async fn bootstrap_remote_host_with_password(
    agent: &MinimalAgent,
    host: &str,
    password: Option<String>,
) -> HostResult<String> {
    bootstrap_remote_host_with_progress(agent, host, password, None).await
}

pub async fn bootstrap_remote_host_with_progress(
    agent: &MinimalAgent,
    host: &str,
    password: Option<String>,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    call_with_progress(
        agent,
        progress_tx,
        SidecarRequest::SshBootstrap {
            op_id: None,
            host_name: host.to_string(),
            password,
        },
        |resp| match resp {
            SidecarResponse::String(s) => Ok(s),
            _ => Err(HostError {
                msg: "Sidecar 返回非预期 SshBootstrap 响应".into(),
            }),
        },
    )
    .await
}

/// 使用 `zhuye serve --resume <sid>` 恢复已断开或历史远端会话并设为前台。
pub async fn remote_resume_with_password(
    agent: &MinimalAgent,
    host_name: String,
    sid: String,
    cwd: Option<String>,
    password: Option<String>,
) -> HostResult<String> {
    remote_resume_with_progress(agent, host_name, sid, cwd, password, None).await
}

pub async fn remote_resume_with_progress(
    agent: &MinimalAgent,
    host_name: String,
    sid: String,
    cwd: Option<String>,
    password: Option<String>,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    let existing_cwd = crate::state::remote::active_sessions(agent)
        .await
        .into_iter()
        .find(|s| s.sid == sid)
        .map(|s| s.cwd)
        .unwrap_or_default();
    let target_cwd = cwd
        .as_deref()
        .map(|s| s.trim_matches(['\r', '\n', '\0']))
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or(existing_cwd);

    if crate::state::parse_tailscale_peer_key(&host_name).is_some() {
        let ep = resolve_tailscale_endpoint(agent, &host_name)
            .await
            .ok_or_else(|| HostError {
                msg: format!("Tailscale 节点端点未找到或已离线: {host_name}"),
            })?;
        return tailscale_resume_session(agent, &ep, &target_cwd, Some(&sid), false, progress_tx)
            .await;
    }

    let dto = call_with_progress(
        agent,
        progress_tx,
        SidecarRequest::SshConnect {
            op_id: None,
            host_name,
            cwd: target_cwd,
            password,
            resume_sid: Some(sid),
        },
        |resp| match resp {
            SidecarResponse::ConnectedSession(d) => Ok(d),
            _ => Err(HostError {
                msg: "Sidecar 返回非预期 SshConnect(--resume) 响应".into(),
            }),
        },
    )
    .await?;
    crate::state::remote::record_connected_remote_session(agent, &dto, false);
    crate::state::remote::bind_foreground_remote(agent, &dto.sid).await;
    Ok(dto.sid)
}

/// 列举远端主机 `$ZHUYE_HOME/sessions/` 下的近期历史主会话。
pub async fn list_remote_history_sessions(
    agent: &MinimalAgent,
    host_name: &str,
    _limit: Option<usize>,
    password: Option<String>,
) -> HostResult<Vec<RemoteHistorySession>> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::SshListHistory {
            host_name: host_name.to_string(),
            password,
        },
    )
    .await?
    {
        SidecarResponse::HistorySessions(list) => Ok(list),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 SshListHistory 响应".into(),
        }),
    }
}

/// 将指定远程会话工作目录切换至目标远端路径。
pub async fn remote_switch_cwd(agent: &MinimalAgent, sid: &str, new_cwd: String) -> HostResult<()> {
    if new_cwd.trim().is_empty() {
        return Err(HostError {
            msg: "远端目标路径不能为空".into(),
        });
    }
    if crate::state::remote::update_session_cwd(agent, sid, new_cwd).await {
        Ok(())
    } else {
        Err(HostError {
            msg: format!("远程会话不存在: {sid}"),
        })
    }
}
