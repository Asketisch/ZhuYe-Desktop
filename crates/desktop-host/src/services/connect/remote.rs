//! `remote-connect` 扩展状态查询、Tailscale P2P 网格发现、统一远程会话与 HTTP 服务控制。

use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use zhuye_protocol::SessionInfo;
pub use zhuye_remote_ipc::{
    DiscoveredTailscalePeer, LiveSessionSummary, QrMatrix, RemoteConfig, RemoteConnectStage,
    RemoteDirBrowseListing, RemoteExtensionHealth, RemoteHost, RemoteSessionInfo, SidecarRequest,
    SidecarResponse, TailscaleMeshDiscovery, TailscalePeerDevice, TailscalePeerEndpoint,
    TailscaleStatus, TailscaleTrustMode, TailscaleUserProfile, encode_qr,
};

use crate::error::{HostError, HostResult};
use crate::remote_ext;
use crate::state::MinimalAgent;

/// 远程配置的脱敏快照（不外泄完整 auth_token）。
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
    pub enable_mobile_web: bool,
    pub trust_mode: TailscaleTrustMode,
    pub allow_remote_write: bool,
    pub local_cli_pin_submodule: bool,
    pub manual_peers: String,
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
            enable_mobile_web: cfg.enable_mobile_web,
            trust_mode: cfg.trust_mode,
            allow_remote_write: cfg.allow_remote_write,
            local_cli_pin_submodule: cfg.local_cli_pin_submodule,
            manual_peers: cfg.manual_peers.clone(),
        }
    }
}

/// 扩展是否已安装且在配置中启用。
pub fn is_remote_extension_ready(agent: &MinimalAgent) -> bool {
    remote_ext::is_remote_extension_ready(agent)
}

/// 查询 `remote-connect` 扩展安装/启用/Sidecar 健康状态。
pub async fn remote_extension_health(agent: &MinimalAgent) -> RemoteExtensionHealth {
    remote_ext::extension_health(agent).await
}

/// 按当前扩展启用与配置状态同步拉起、更新或停止 Sidecar（仅当已安装且启用时启动）。
pub async fn sync_remote_extension_runtime(agent: &MinimalAgent) {
    if let Err(err) = remote_ext::sync_extension_state(agent).await {
        tracing::warn!(target: "zhuye_remote", %err, "同步 remote-connect Sidecar 状态失败");
    }
}

/// 读取当前远程配置快照。
pub fn get_remote_config(agent: &MinimalAgent) -> RemoteConfigSnapshot {
    RemoteConfigSnapshot::from(&agent.remote_config())
}

/// 写入进程内远程配置并持久化至 `$ZHUYE_HOME/remote.toml`，同时异步通知运行中的 Sidecar 热更新。
pub fn set_remote_config(agent: &MinimalAgent, cfg: RemoteConfig) -> RemoteConfigSnapshot {
    let saved = agent.set_remote_config(cfg);
    let agent_c = agent.clone();
    agent.spawn_task(async move {
        let _ = remote_ext::sync_extension_state(&agent_c).await;
    });
    RemoteConfigSnapshot::from(&saved)
}

/// 带建连阶段进度实时转发的 Sidecar RPC 调用辅助。
pub(super) async fn call_with_progress<F, T>(
    agent: &MinimalAgent,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
    req: SidecarRequest,
    extract: F,
) -> HostResult<T>
where
    F: FnOnce(SidecarResponse) -> HostResult<T>,
{
    let op_id = progress_tx.map(|_| uuid::Uuid::new_v4().to_string());
    let forward_task = progress_tx.and_then(|tx| {
        let id = op_id.clone()?;
        let mut rx = remote_ext::subscribe_progress(agent);
        let tx_c = tx.clone();
        Some(tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok((ev_id, stage)) => {
                        if ev_id == id {
                            let _ = tx_c.send(stage);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::debug!(
                            dropped,
                            "remote connect progress broadcast lagged; continuing"
                        );
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }))
    });
    let req_with_op = inject_op_id(req, op_id);
    let res = remote_ext::call_sidecar(agent, req_with_op).await;
    if let Some(handle) = forward_task {
        handle.abort();
    }
    extract(res?)
}

fn inject_op_id(req: SidecarRequest, op_id: Option<String>) -> SidecarRequest {
    match req {
        SidecarRequest::PeerResumeSession {
            endpoint,
            cwd,
            sid,
            unhide,
            ..
        } => SidecarRequest::PeerResumeSession {
            op_id,
            endpoint,
            cwd,
            sid,
            unhide,
        },
        SidecarRequest::SshBootstrap {
            host_name,
            password,
            ..
        } => SidecarRequest::SshBootstrap {
            op_id,
            host_name,
            password,
        },
        SidecarRequest::SshConnect {
            host_name,
            cwd,
            password,
            resume_sid,
            ..
        } => SidecarRequest::SshConnect {
            op_id,
            host_name,
            cwd,
            password,
            resume_sid,
        },
        other => other,
    }
}

/// 探测本机 Tailscale 运行状态。
pub async fn tailscale_detect(agent: &MinimalAgent) -> HostResult<TailscaleStatus> {
    match remote_ext::call_sidecar(agent, SidecarRequest::TailscaleDetect).await? {
        SidecarResponse::TailscaleStatus(st) => Ok(*st),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 TailscaleDetect 响应".into(),
        }),
    }
}

/// 返回 Tailscale daemon 启动建议命令。
pub async fn tailscale_daemon_command(agent: &MinimalAgent) -> HostResult<String> {
    match remote_ext::call_sidecar(agent, SidecarRequest::TailscaleDaemonCommand).await? {
        SidecarResponse::String(s) => Ok(s),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 TailscaleDaemonCommand 响应".into(),
        }),
    }
}

/// 扫描并探测本机及同 Tailscale 账号在线桌面节点。
pub async fn discover_tailscale_mesh(agent: &MinimalAgent) -> HostResult<TailscaleMeshDiscovery> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::DiscoverMesh {
            extra_manual_targets: Vec::new(),
        },
    )
    .await?
    {
        SidecarResponse::MeshDiscovery(snap) => Ok(*snap),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 DiscoverMesh 响应".into(),
        }),
    }
}

/// 通过手动 `IP` / `IP:port` / `URL` 直接探测对端节点。
pub async fn probe_manual_tailscale_peer(
    agent: &MinimalAgent,
    target: &str,
    port_override: Option<u16>,
) -> HostResult<DiscoveredTailscalePeer> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::ProbeManualPeer {
            target: target.to_string(),
            port_override,
        },
    )
    .await?
    {
        SidecarResponse::DiscoveredPeer(peer) => Ok(*peer),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 ProbeManualPeer 响应".into(),
        }),
    }
}

/// 浏览指定 Tailscale 节点上的目录树。
pub async fn browse_tailscale_peer_dirs(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    path: Option<&str>,
) -> HostResult<RemoteDirBrowseListing> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::BrowsePeerDirs {
            endpoint: endpoint.clone(),
            path: path.map(ToOwned::to_owned),
        },
    )
    .await?
    {
        SidecarResponse::DirListing(l) => Ok(l),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 BrowsePeerDirs 响应".into(),
        }),
    }
}

/// 拉取同账户 Tailscale 节点上的历史会话清单。
pub async fn list_tailscale_peer_sessions(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::ListPeerSessions {
            endpoint: endpoint.clone(),
            workspace: workspace.map(ToOwned::to_owned),
            limit,
            offset,
        },
    )
    .await?
    {
        SidecarResponse::PeerSessions(list) => Ok(list),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 ListPeerSessions 响应".into(),
        }),
    }
}

/// 拉取同账户 Tailscale 节点当前打开的实时会话列表（foreground / background / hosted）。
pub async fn list_tailscale_peer_live_sessions(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
) -> HostResult<Vec<LiveSessionSummary>> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::ListPeerLiveSessions {
            endpoint: endpoint.clone(),
        },
    )
    .await?
    {
        SidecarResponse::LiveSessions(list) => Ok(list),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 ListPeerLiveSessions 响应".into(),
        }),
    }
}

/// 拉取同账户 Tailscale 节点指定会话快照（包含历史记录、运行态、挂起交互与在途流预览）。
pub async fn fetch_tailscale_peer_snapshot(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    sid: &str,
    workspace: Option<&str>,
) -> HostResult<serde_json::Value> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::FetchPeerSessionSnapshot {
            endpoint: endpoint.clone(),
            sid: sid.to_string(),
            workspace: workspace.map(ToOwned::to_owned),
        },
    )
    .await?
    {
        SidecarResponse::Json(v) => Ok(v),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 FetchPeerSessionSnapshot 响应".into(),
        }),
    }
}

/// 合并远端某工作区的实时会话与历史会话条目。
#[derive(Debug, Clone)]
pub struct RemoteWorkspaceSessionEntry {
    pub info: SessionInfo,
    pub host_key: String,
    pub running: bool,
    pub pending_count: usize,
    pub slot: Option<String>,
    pub readonly: bool,
}

fn remote_ws_match_key(raw: &str) -> String {
    let norm = crate::workspace::normalize_remote_path(raw);
    if norm == "/" {
        norm
    } else {
        norm.trim_end_matches('/').to_string()
    }
}

/// 并发拉取指定 Tailscale 节点工作区的实时会话与历史会话并合并（自动登记元数据供点击直连）。
pub async fn list_remote_workspace_sessions(
    agent: &MinimalAgent,
    host_key: &str,
    workspace: &str,
) -> HostResult<Vec<RemoteWorkspaceSessionEntry>> {
    let ep = resolve_tailscale_endpoint(agent, host_key)
        .await
        .ok_or_else(|| HostError {
            msg: format!("Tailscale 节点端点未找到或已离线: {host_key}"),
        })?;
    let (live_res, hist_res) = tokio::join!(
        list_tailscale_peer_live_sessions(agent, &ep),
        list_tailscale_peer_sessions(agent, &ep, Some(workspace), Some(50), None),
    );
    let live_list = match live_res {
        Ok(list) => list,
        Err(live_err) => {
            if let Err(_hist_err) = &hist_res {
                return Err(live_err);
            }
            tracing::debug!(target: "zhuye_remote", %live_err, host = host_key, "拉取对端实时会话失败，仅展示历史会话");
            Vec::new()
        }
    };
    let hist_list = match hist_res {
        Ok(list) => list,
        Err(hist_err) => {
            tracing::debug!(target: "zhuye_remote", %hist_err, host = host_key, "拉取对端历史会话失败，仅展示实时会话");
            Vec::new()
        }
    };

    let norm_ws = crate::workspace::normalize_remote_path(workspace);
    let target_key = remote_ws_match_key(workspace);
    let mut by_sid: std::collections::HashMap<String, RemoteWorkspaceSessionEntry> =
        std::collections::HashMap::new();

    for mut info in hist_list {
        let sid_str = info.session_id.to_string();
        info.workspace = Some(norm_ws.clone());
        by_sid.insert(
            sid_str,
            RemoteWorkspaceSessionEntry {
                info,
                host_key: host_key.to_string(),
                running: false,
                pending_count: 0,
                slot: None,
                readonly: false,
            },
        );
    }

    for live in live_list {
        if remote_ws_match_key(&live.workspace) != target_key {
            continue;
        }
        let Ok(tid) = zhuye_protocol::ThreadId::parse_str(&live.session_id) else {
            continue;
        };
        if let Some(existing) = by_sid.get_mut(&live.session_id) {
            existing.running = live.running;
            existing.pending_count = live.pending_count;
            existing.slot = Some(live.slot);
            existing.readonly = live.readonly;
            if existing.info.title.is_none() && !live.title.trim().is_empty() {
                existing.info.title = Some(live.title);
            }
            if existing.info.model.is_empty() && !live.model.trim().is_empty() {
                existing.info.model = live.model;
            }
        } else {
            let info = SessionInfo {
                session_id: tid,
                model: live.model,
                started_at: chrono::Utc::now(),
                message_count: 0,
                title: (!live.title.trim().is_empty()).then_some(live.title),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_usd: None,
                workspace: Some(norm_ws.clone()),
                parent_session_id: None,
            };
            by_sid.insert(
                live.session_id,
                RemoteWorkspaceSessionEntry {
                    info,
                    host_key: host_key.to_string(),
                    running: live.running,
                    pending_count: live.pending_count,
                    slot: Some(live.slot),
                    readonly: live.readonly,
                },
            );
        }
    }

    let mut out: Vec<RemoteWorkspaceSessionEntry> = by_sid.into_values().collect();
    for entry in &out {
        agent
            .sessions()
            .upsert_remote_session_meta(crate::state::RemoteSessionSummary {
                session_id: entry.info.session_id.to_string(),
                model: entry.info.model.clone(),
                started_at: entry.info.started_at,
                message_count: entry.info.message_count,
                title: entry.info.title.clone(),
                workspace: Some(norm_ws.clone()),
                host: host_key.to_string(),
            });
    }
    out.sort_by(|a, b| {
        b.running
            .cmp(&a.running)
            .then_with(|| b.slot.is_some().cmp(&a.slot.is_some()))
            .then_with(|| b.info.started_at.cmp(&a.info.started_at))
    });
    Ok(out)
}

/// 连接或恢复 Tailscale P2P 对端会话并绑定到本机前台。
pub async fn tailscale_resume_session(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    sid: Option<&str>,
    unhide: bool,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    let dto = call_with_progress(
        agent,
        progress_tx,
        SidecarRequest::PeerResumeSession {
            op_id: None,
            endpoint: endpoint.clone(),
            cwd: cwd.to_string(),
            sid: sid.map(ToOwned::to_owned),
            unhide,
        },
        |resp| match resp {
            SidecarResponse::ConnectedSession(d) => Ok(d),
            _ => Err(HostError {
                msg: "Sidecar 返回非预期 PeerResumeSession 响应".into(),
            }),
        },
    )
    .await?;
    crate::state::remote::record_connected_remote_session(agent, &dto, unhide);
    crate::state::remote::bind_foreground_remote(agent, &dto.sid).await;
    Ok(dto.sid)
}

/// 解析已保存/缓存的 `ts:<node_id>` 对端端点。
pub async fn resolve_tailscale_endpoint(
    agent: &MinimalAgent,
    host_key: &str,
) -> Option<TailscalePeerEndpoint> {
    match remote_ext::call_sidecar(
        agent,
        SidecarRequest::ResolvePeerEndpoint {
            host_key: host_key.to_string(),
        },
    )
    .await
    .ok()?
    {
        SidecarResponse::OptionalEndpoint(ep) => ep,
        _ => None,
    }
}

/// 统一建连（支持 SSH host 名称或 `ts:<node_id>` Tailscale 节点）。
pub async fn remote_connect(agent: &MinimalAgent, host: &str, cwd: &str) -> HostResult<String> {
    remote_connect_with_password(agent, host, cwd, None).await
}

pub async fn remote_connect_with_password(
    agent: &MinimalAgent,
    host: &str,
    cwd: &str,
    password: Option<String>,
) -> HostResult<String> {
    remote_connect_with_progress(agent, host, cwd, password, None).await
}

pub async fn remote_connect_with_progress(
    agent: &MinimalAgent,
    host: &str,
    cwd: &str,
    password: Option<String>,
    progress_tx: Option<&UnboundedSender<RemoteConnectStage>>,
) -> HostResult<String> {
    if crate::state::parse_tailscale_peer_key(host).is_some() {
        let ep = resolve_tailscale_endpoint(agent, host)
            .await
            .ok_or_else(|| HostError {
                msg: format!("Tailscale 节点端点未找到或已离线: {host}"),
            })?;
        return tailscale_resume_session(agent, &ep, cwd, None, true, progress_tx).await;
    }
    let dto = call_with_progress(
        agent,
        progress_tx,
        SidecarRequest::SshConnect {
            op_id: None,
            host_name: host.to_string(),
            cwd: cwd.to_string(),
            password,
            resume_sid: None,
        },
        |resp| match resp {
            SidecarResponse::ConnectedSession(d) => Ok(d),
            _ => Err(HostError {
                msg: "Sidecar 返回非预期 SshConnect 响应".into(),
            }),
        },
    )
    .await?;
    crate::state::remote::record_connected_remote_session(agent, &dto, true);
    Ok(dto.sid)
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

/// 清除当前远程前台绑定。
pub fn clear_foreground_remote(agent: &MinimalAgent) {
    crate::state::remote::set_foreground_remote(agent, None);
}

/// 断开并移除远程会话。
pub async fn remote_disconnect(agent: &MinimalAgent, sid: &str) -> HostResult<()> {
    crate::state::remote::disconnect(agent, sid)
        .await
        .map_err(HostError::from)
}

/// 列出全部已知远程会话（含 Tailscale P2P 与 SSH）。
pub async fn list_remote_sessions(agent: &MinimalAgent) -> Vec<RemoteSessionInfo> {
    crate::state::remote::active_sessions(agent).await
}

/// 启动 HTTP / Tailscale P2P 服务端并返回实际绑定端口。
pub async fn status_server_start(agent: &MinimalAgent, port: Option<u16>) -> HostResult<u16> {
    match remote_ext::call_sidecar(agent, SidecarRequest::StatusServerStart { port }).await? {
        SidecarResponse::OptionalU16(Some(p)) => Ok(p),
        SidecarResponse::OptionalU16(None) => Err(HostError {
            msg: "status server 未返回绑定端口".into(),
        }),
        _ => Err(HostError {
            msg: "Sidecar 返回非预期 StatusServerStart 响应".into(),
        }),
    }
}

/// 停止 HTTP / Tailscale P2P 服务端。
pub async fn status_server_stop(agent: &MinimalAgent) {
    let _ = remote_ext::try_call_if_running(agent, SidecarRequest::StatusServerStop).await;
}

/// 查询当前已绑定的本地监听端口。
pub fn status_server_state(agent: &MinimalAgent) -> Option<u16> {
    remote_ext::status_server_port(agent)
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
