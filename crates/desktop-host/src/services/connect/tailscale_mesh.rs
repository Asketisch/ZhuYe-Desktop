//! Tailscale 同账号节点发现、目录浏览、共享工作区与宿主机自启服务。

use std::time::Duration;

use serde::Serialize;
use zhuye_protocol::SessionInfo;

use crate::domain::tailscale::{TailscalePeerDevice, TailscaleStatus, TailscaleUserProfile};
use crate::error::{HostError, HostResult};
use crate::services::connect::remote_ops::RemoteDirBrowseListing;
use crate::state::remote::RemoteConnectStage;
use crate::state::tailscale_remote::client;
use crate::state::{
    MinimalAgent, TailscalePeerEndpoint, parse_tailscale_peer_key, tailscale_peer_key,
};
use crate::tailscale_server::routes_meta::{
    SharedWorkspaceEntry, TailscalePeerIdentity, collect_shared_local_workspaces,
};

/// Tailscale 网格中探测到的同账号/对端设备状态与共享工作区清单。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredTailscalePeer {
    pub node_id: String,
    pub peer_key: String,
    pub display_name: String,
    pub dns_name: String,
    pub host_name: String,
    pub tailscale_ips: Vec<String>,
    pub os: String,
    pub online: bool,
    pub same_user: bool,
    pub has_ssh_host_keys: bool,
    pub owner_login: String,
    pub owner_display_name: String,
    pub profile_pic_url: Option<String>,
    pub server_port: u16,
    pub base_url: String,
    pub service_reachable: bool,
    pub share_workspaces: bool,
    pub allow_remote_write: bool,
    pub desktop_version: Option<String>,
    pub submodule_version: Option<String>,
    pub workspaces: Vec<SharedWorkspaceEntry>,
    pub probe_error: Option<String>,
}

impl DiscoveredTailscalePeer {
    pub fn to_endpoint(&self, auth_token: Option<String>) -> TailscalePeerEndpoint {
        TailscalePeerEndpoint {
            node_id: self.node_id.clone(),
            display_name: self.display_name.clone(),
            base_url: self.base_url.clone(),
            dns_name: self.dns_name.clone(),
            owner_login: self.owner_login.clone(),
            auth_token,
        }
    }
}

/// 一次完整的本机 + 同账号 Tailscale 桌面端拓扑发现快照。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleMeshDiscovery {
    pub local_status: TailscaleStatus,
    pub local_server_port: Option<u16>,
    pub local_shared_workspaces: Vec<SharedWorkspaceEntry>,
    pub peers: Vec<DiscoveredTailscalePeer>,
}

fn candidate_base_url(peer: &TailscalePeerDevice, port: u16) -> Option<String> {
    if let Some(ip4) = peer.ipv4.first() {
        return Some(format!("http://{ip4}:{port}"));
    }
    if let Some(clean_dns) = peer
        .dns_name
        .as_deref()
        .map(|s| s.trim_end_matches('.'))
        .filter(|s| !s.is_empty())
    {
        return Some(format!("http://{clean_dns}:{port}"));
    }
    peer.ipv6
        .first()
        .map(|ip6| format!("http://[{ip6}]:{port}"))
}

async fn probe_single_peer(
    peer: TailscalePeerDevice,
    self_user: Option<TailscaleUserProfile>,
    port: u16,
    token: Option<String>,
) -> DiscoveredTailscalePeer {
    let dns_name = peer.dns_name.clone().unwrap_or_default();
    let display_name = if !dns_name.is_empty() {
        dns_name.clone()
    } else if !peer.host_name.is_empty() {
        peer.host_name.clone()
    } else {
        peer.node_id.clone()
    };
    let peer_key = tailscale_peer_key(&peer.node_id);
    let base_url = candidate_base_url(&peer, port).unwrap_or_default();
    let mut tailscale_ips = peer.ipv4.clone();
    tailscale_ips.extend(peer.ipv6.iter().cloned());

    let default_login = if peer.is_same_user {
        self_user
            .as_ref()
            .map(|u| u.login_name.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let default_owner = if peer.is_same_user {
        self_user
            .as_ref()
            .map(|u| u.display_name.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };

    let mut row = DiscoveredTailscalePeer {
        node_id: peer.node_id.clone(),
        peer_key,
        display_name: display_name.clone(),
        dns_name: dns_name.clone(),
        host_name: peer.host_name.clone(),
        tailscale_ips,
        os: peer.os.clone().unwrap_or_default(),
        online: peer.online,
        same_user: peer.is_same_user,
        has_ssh_host_keys: peer.has_ssh_host_keys,
        owner_login: default_login.clone(),
        owner_display_name: default_owner,
        profile_pic_url: self_user
            .filter(|_| peer.is_same_user)
            .and_then(|u| u.profile_pic_url),
        server_port: port,
        base_url: base_url.clone(),
        service_reachable: false,
        share_workspaces: false,
        allow_remote_write: false,
        desktop_version: None,
        submodule_version: None,
        workspaces: Vec::new(),
        probe_error: None,
    };

    if !peer.online || !peer.is_same_user || base_url.is_empty() {
        return row;
    }

    let ep = TailscalePeerEndpoint {
        node_id: peer.node_id,
        display_name,
        base_url,
        dns_name,
        owner_login: default_login,
        auth_token: token,
    };

    let probe = tokio::time::timeout(Duration::from_secs(2), async {
        let ident: TailscalePeerIdentity = client::fetch_identity(&ep).await?;
        let workspaces = if ident.share_workspaces {
            client::fetch_workspaces(&ep).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok::<_, String>((ident, workspaces))
    })
    .await;

    match probe {
        Ok(Ok((ident, workspaces))) => {
            row.service_reachable = true;
            row.share_workspaces = ident.share_workspaces;
            row.allow_remote_write = ident.allow_remote_write;
            row.desktop_version = Some(ident.desktop_version);
            row.submodule_version = Some(ident.submodule_version);
            if ident.profile_pic_url.is_some() {
                row.profile_pic_url = ident.profile_pic_url;
            }
            if !ident.login_name.is_empty() {
                row.owner_login = ident.login_name;
            }
            if !ident.display_name.is_empty() {
                row.owner_display_name = ident.display_name;
            }
            row.workspaces = workspaces;
        }
        Ok(Err(e)) => {
            row.probe_error = Some(e);
        }
        Err(_) => {
            row.probe_error = Some("连接超时（对端未开启 P2P /status 服务或防火墙拦截）".into());
        }
    }
    row
}

/// 并发探测同一 Tailnet 下的同账号桌面节点与共享目录列表。
pub async fn discover_tailscale_mesh(agent: &MinimalAgent) -> TailscaleMeshDiscovery {
    let local_status = crate::domain::tailscale::detect().await;
    let local_server_port = super::status_server_state();
    let local_shared_workspaces = collect_shared_local_workspaces(agent);
    let remote_cfg = agent.remote_config();
    let probe_port = if remote_cfg.port == 0 {
        4732
    } else {
        remote_cfg.port
    };
    let token = remote_cfg.auth_token;
    let self_user = local_status.self_user.clone();

    let futs = local_status
        .peers
        .clone()
        .into_iter()
        .map(|peer| probe_single_peer(peer, self_user.clone(), probe_port, token.clone()));
    let peers: Vec<DiscoveredTailscalePeer> = futures_util::future::join_all(futs).await;

    for peer in &peers {
        if peer.service_reachable && !peer.base_url.is_empty() {
            let ep = peer.to_endpoint(token.clone());
            crate::state::tailscale_remote::register_endpoint(agent, ep).await;
        }
    }

    TailscaleMeshDiscovery {
        local_status,
        local_server_port,
        local_shared_workspaces,
        peers,
    }
}

/// 浏览指定 Tailscale 同账号对端节点的文件系统目录（复用 SSH 同款 `RemoteDirBrowseListing`）。
pub async fn browse_tailscale_peer_dirs(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    path: Option<&str>,
) -> HostResult<RemoteDirBrowseListing> {
    crate::state::tailscale_remote::register_endpoint(agent, endpoint.clone()).await;
    client::browse_dirs(endpoint, path).await
}

/// 枚举对端节点在某工作区（或全局）的历史会话列表。
pub async fn list_tailscale_peer_sessions(
    endpoint: &TailscalePeerEndpoint,
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>> {
    client::list_sessions(endpoint, workspace, limit, offset).await
}

/// 恢复对端节点上的历史会话并绑定为当前前台远程会话。
pub async fn tailscale_resume_session(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    sid: &str,
    cwd: &str,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    let sid_out = crate::state::tailscale_remote::connect_or_resume_with_progress(
        agent,
        endpoint,
        cwd,
        Some(sid),
        progress_tx,
    )
    .await
    .map_err(|msg| HostError { msg })?;
    crate::state::tailscale_remote::bind_foreground(agent, &sid_out).await;
    Ok(sid_out)
}

/// 启动时若配置了 `auto_start_daemon` 且检测到本机 Tailscale 正在运行，则自动拉起 P2P 服务。
pub async fn auto_start_tailscale_server_if_enabled(agent: &MinimalAgent) {
    let cfg = agent.remote_config();
    if !cfg.auto_start_daemon || super::status_server_state().is_some() {
        return;
    }
    let ts = crate::domain::tailscale::detect().await;
    if !ts.running {
        return;
    }
    let port = if cfg.port == 0 { 4732 } else { cfg.port };
    match super::status_server_start(agent, Some(port)).await {
        Ok(bound) => {
            tracing::info!(
                port = bound,
                "Tailscale 同账号 P2P 共享服务已随桌面自动启动"
            );
        }
        Err(e) => {
            tracing::warn!(port, error = %e.msg, "自动启动 Tailscale P2P 共享服务失败");
        }
    }
}

/// 若已持久化了 `ts:<node_id>` 端点则返回端点快照。
pub async fn resolve_tailscale_endpoint(
    agent: &MinimalAgent,
    host_key: &str,
) -> Option<TailscalePeerEndpoint> {
    parse_tailscale_peer_key(host_key)?;
    crate::state::tailscale_remote::resolve_endpoint(agent, host_key).await
}
