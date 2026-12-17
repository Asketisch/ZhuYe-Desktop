//! Tailscale P2P 服务器元数据端点：`/status`、`/v1/identity`、`/v1/workspaces`、`/v1/fs/browse`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::auth::percent_decode;
use crate::domain::submodule_cli::upstream_submodule_version;
use crate::domain::tailscale::TailscaleStatus;
use crate::services::connect::remote_ops::{RemoteDirBrowseListing, RemoteDirEntry};
use crate::state::MinimalAgent;

/// 对端共享的身份快照（供同 Tailscale 账号其他桌面端展示节点头像、邮箱与能力开关）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TailscalePeerIdentity {
    pub node_id: String,
    pub dns_name: String,
    pub host_name: String,
    pub tailscale_ips: Vec<String>,
    pub user_id: Option<i64>,
    pub login_name: String,
    pub display_name: String,
    pub profile_pic_url: Option<String>,
    pub os: String,
    pub desktop_version: String,
    pub submodule_version: String,
    pub share_workspaces: bool,
    pub allow_remote_write: bool,
    pub server_port: u16,
}

/// 暴露给同账户对端的共享工作区摘要。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedWorkspaceEntry {
    pub path: String,
    pub label: String,
    pub last_used: u64,
    pub session_count: usize,
    pub is_current: bool,
}

/// 解析 URL query string 为键值映射（支持 `application/x-www-form-urlencoded` 解码）。
pub(crate) fn parse_query_map(query: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(q) = query else { return map };
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

/// 处理 `GET /status`（保持与历史 `/status` 探活字段兼容）。
pub(crate) fn handle_status(agent: &MinimalAgent) -> (u16, String) {
    let status = agent.agent_status();
    let remote = agent.remote_config();
    let payload = serde_json::json!({
        "status": "ok",
        "ready": status.ready,
        "model": status.model,
        "workspace": status.workspace,
        "active_agent": agent.active_agent(),
        "session_id": agent.bound_session_id().map(|s| s.to_string()),
        "share_workspaces": remote.share_workspaces,
        "allow_remote_write": remote.allow_remote_write,
        "trust_mode": remote.trust_mode,
        "version": env!("CARGO_PKG_VERSION"),
        "submodule_version": upstream_submodule_version(),
    });
    (200, payload.to_string())
}

/// 处理 `GET /v1/identity`：返回本机 Tailscale 账号档案与共享策略。
pub(crate) async fn handle_identity(
    agent: &MinimalAgent,
    ts_cached: Option<&TailscaleStatus>,
    port: u16,
) -> (u16, String) {
    let remote = agent.remote_config();
    let ts = match ts_cached {
        Some(c) => c.clone(),
        None => crate::domain::tailscale::detect().await,
    };
    let user = ts.self_user.as_ref();
    let mut tailscale_ips = ts.ipv4.clone();
    tailscale_ips.extend(ts.ipv6.iter().cloned());
    let identity = TailscalePeerIdentity {
        node_id: ts.self_node_id.clone().unwrap_or_else(|| {
            ts.dns_name
                .clone()
                .unwrap_or_else(|| "local-node".to_string())
        }),
        dns_name: ts.dns_name.clone().unwrap_or_default(),
        host_name: ts.host_name.clone().unwrap_or_default(),
        tailscale_ips,
        user_id: user.map(|u| u.user_id),
        login_name: user.map(|u| u.login_name.clone()).unwrap_or_default(),
        display_name: user
            .map(|u| {
                if u.display_name.is_empty() {
                    u.login_name.clone()
                } else {
                    u.display_name.clone()
                }
            })
            .unwrap_or_default(),
        profile_pic_url: user.and_then(|u| u.profile_pic_url.clone()),
        os: std::env::consts::OS.to_string(),
        desktop_version: env!("CARGO_PKG_VERSION").to_string(),
        submodule_version: upstream_submodule_version().to_string(),
        share_workspaces: remote.share_workspaces,
        allow_remote_write: remote.allow_remote_write,
        server_port: port,
    };
    (
        200,
        serde_json::to_string(&identity).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// 收集本机允许对同 Tailscale 账号共享的本地非隐藏工作区列表。
pub(crate) fn collect_shared_local_workspaces(agent: &MinimalAgent) -> Vec<SharedWorkspaceEntry> {
    if !agent.remote_config().share_workspaces {
        return Vec::new();
    }
    let current_ws = if agent.is_unassigned_workspace() {
        None
    } else {
        Some(agent.workspace())
    };
    let history = agent
        .inner
        .host_workspace
        .list_history()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in history {
        // 只共享本机真实目录；排除隐藏条目和来自其他远程主机的代理条目避免循环转包。
        if item.hidden || item.remote_host.is_some() {
            continue;
        }
        let p = PathBuf::from(&item.path);
        if !p.is_dir() {
            continue;
        }
        let is_current = current_ws
            .as_ref()
            .is_some_and(|cur| crate::workspace::same_path(cur, &p));
        let label = if item.label.trim().is_empty() {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| item.path.clone())
        } else {
            item.label
        };
        out.push(SharedWorkspaceEntry {
            path: item.path,
            label,
            last_used: item.last_used,
            session_count: item.session_count,
            is_current,
        });
    }
    if let Some(cur) = current_ws
        && cur.is_dir()
        && !out
            .iter()
            .any(|e| crate::workspace::same_path(Path::new(&e.path), &cur))
    {
        let label = cur
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| cur.display().to_string());
        out.insert(
            0,
            SharedWorkspaceEntry {
                path: cur.display().to_string(),
                label,
                last_used: 0,
                session_count: 0,
                is_current: true,
            },
        );
    }
    out
}

/// 处理 `GET /v1/workspaces`。
pub(crate) fn handle_workspaces(agent: &MinimalAgent) -> (u16, String) {
    let entries = collect_shared_local_workspaces(agent);
    (
        200,
        serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string()),
    )
}

/// 处理 `GET /v1/fs/browse?path=...`：列出本机任意目录供对端 Tailscale 目录选择器打开。
pub(crate) fn handle_fs_browse(
    agent: &MinimalAgent,
    query: &HashMap<String, String>,
) -> (u16, String) {
    if !agent.remote_config().share_workspaces {
        return json_err(403, "workspace sharing is disabled on this device");
    }
    let home = dirs::home_dir()
        .map(|h| h.display().to_string())
        .unwrap_or_else(|| "/".to_string());
    let req_path = query
        .get("path")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(home.as_str());
    if req_path.chars().any(char::is_control) {
        return json_err(400, "path contains invalid control characters");
    }
    let target = PathBuf::from(req_path);
    let canon = match std::fs::canonicalize(&target) {
        Ok(p) if p.is_dir() => p,
        Ok(_) => return json_err(400, &format!("not a directory: {req_path}")),
        Err(e) => return json_err(404, &format!("directory inaccessible: {e}")),
    };
    let mut dirs = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&canon) {
        for item in rd.filter_map(Result::ok) {
            let name = item.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if item.file_type().is_ok_and(|ft| ft.is_dir()) {
                dirs.push(RemoteDirEntry {
                    name,
                    path: item.path().display().to_string(),
                });
            }
        }
    }
    dirs.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    dirs.truncate(500);
    let parent_dir = canon.parent().map(|p| p.display().to_string());
    let listing = RemoteDirBrowseListing {
        current_dir: canon.display().to_string(),
        parent_dir,
        dirs,
        zhuye_installed: Some(true),
        remote_platform: Some(format!(
            "{} {}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
        zhuye_version: Some(env!("CARGO_PKG_VERSION").to_string()),
        submodule_version: upstream_submodule_version().to_string(),
        needs_cli_upgrade: false,
    };
    (
        200,
        serde_json::to_string(&listing).unwrap_or_else(|_| "{}".to_string()),
    )
}

pub(crate) fn json_err(status: u16, msg: &str) -> (u16, String) {
    (status, serde_json::json!({ "error": msg }).to_string())
}
