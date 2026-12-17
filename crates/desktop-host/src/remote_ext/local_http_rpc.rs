//! P2P 入站工作区、目录浏览、源码检索、Git 与会话查询的宿主侧处理函数。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_protocol::ThreadId;
use zhuye_remote_ipc::{RemoteDirBrowseListing, RemoteDirEntry, SharedWorkspaceEntry};

use crate::domain::submodule_cli::upstream_submodule_version;
use crate::error::HostResult;
use crate::services::search::SearchRank;
use crate::services::{files, search, sessions};
use crate::state::MinimalAgent;

pub(super) fn json_err(status: u16, msg: &str) -> (u16, String) {
    (status, serde_json::json!({ "error": msg }).to_string())
}

pub(super) fn parse_body<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, (u16, String)> {
    serde_json::from_slice(body).map_err(|e| json_err(400, &format!("invalid JSON body: {e}")))
}

pub(super) fn map_host<T: Serialize>(res: HostResult<T>) -> (u16, String) {
    match res {
        Ok(v) => (
            200,
            serde_json::to_string(&v).unwrap_or_else(|_| "null".to_string()),
        ),
        Err(e) => json_err(400, &e.msg),
    }
}

/// 保留目录名可能合法存在的首尾空格（仅当原路径不存在且 trim 后存在时才去首尾空白）。
pub(crate) fn resolve_exact_existing_dir(raw: &str) -> Result<PathBuf, (u16, String)> {
    let clean = raw.trim_matches(['\r', '\n', '\0']);
    if clean.trim().is_empty() || clean.chars().any(char::is_control) {
        return Err(json_err(400, "invalid workspace path"));
    }
    let primary = Path::new(clean);
    let candidate = if primary.exists() {
        primary
    } else {
        let fallback = Path::new(clean.trim());
        if fallback.exists() { fallback } else { primary }
    };
    match std::fs::canonicalize(candidate) {
        Ok(p) if p.is_dir() => Ok(p),
        Ok(_) => Err(json_err(
            400,
            &format!("workspace is not a directory: {clean}"),
        )),
        Err(e) => Err(json_err(404, &format!("workspace not found: {e}"))),
    }
}

pub(super) fn require_workspace(
    agent: &MinimalAgent,
    raw_ws: &str,
    require_write: bool,
) -> Result<PathBuf, (u16, String)> {
    let cfg = agent.remote_config();
    if !cfg.share_workspaces {
        return Err(json_err(
            403,
            "workspace sharing is disabled on this device",
        ));
    }
    if require_write && !cfg.allow_remote_write {
        return Err(json_err(
            403,
            "remote write operations are disabled by peer",
        ));
    }
    resolve_exact_existing_dir(raw_ws)
}

/// 收集本机允许对同 Tailscale 账号共享的本地非隐藏工作区（严格过滤已删除/不存在的目录）。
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

fn handle_fs_browse(agent: &MinimalAgent, query: &HashMap<String, String>) -> (u16, String) {
    if !agent.remote_config().share_workspaces {
        return json_err(403, "workspace sharing is disabled on this device");
    }
    let home = dirs::home_dir()
        .map(|h| h.display().to_string())
        .unwrap_or_else(|| "/".to_string());
    let req_path = query
        .get("path")
        .map(|s| s.trim_matches(['\r', '\n', '\0']))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(home.as_str());
    let canon = match resolve_exact_existing_dir(req_path) {
        Ok(c) => c,
        Err(err) => return err,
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
    dirs.sort_by_key(|a| a.name.to_ascii_lowercase());
    dirs.truncate(500);
    let listing = RemoteDirBrowseListing {
        current_dir: canon.display().to_string(),
        parent_dir: canon.parent().map(|p| p.display().to_string()),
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

/// 处理来自 Sidecar HTTP 服务的本地工作区 / 会话 RPC 转发。
pub(crate) async fn handle_local_http_rpc(
    agent: &MinimalAgent,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
) -> (u16, String) {
    if method == "GET" && path == "/v1/fs/browse" {
        return handle_fs_browse(agent, query);
    }
    if method == "GET" && path == "/v1/sessions" {
        if !agent.remote_config().share_workspaces {
            return json_err(403, "workspace sharing is disabled on this device");
        }
        let ws = query
            .get("workspace")
            .map(String::as_str)
            .filter(|s| !s.is_empty());
        let limit = query.get("limit").and_then(|s| s.parse::<usize>().ok());
        let offset = query.get("offset").and_then(|s| s.parse::<usize>().ok());
        return map_host(sessions::list_sessions(ws, limit, offset));
    }
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/v1/sessions/")
        && let Some(sid_str) = rest.strip_suffix("/records")
    {
        if !agent.remote_config().share_workspaces {
            return json_err(403, "workspace sharing is disabled on this device");
        }
        let Ok(sid) = ThreadId::parse_str(sid_str) else {
            return json_err(400, "invalid session id");
        };
        return map_host(sessions::replay_session_records(sid).await);
    }

    if method != "POST" {
        return json_err(404, "not found");
    }

    match path {
        "/v1/fs/list" => {
            #[derive(Deserialize)]
            struct Req {
                workspace: String,
                #[serde(default)]
                path: Option<String>,
                #[serde(default)]
                max_depth: Option<usize>,
            }
            let req: Req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(files::list_dir_at(&ws, req.path.as_deref(), req.max_depth))
        }
        "/v1/fs/read" => {
            #[derive(Deserialize)]
            struct Req {
                workspace: String,
                path: String,
            }
            let req: Req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(files::read_file_at(&ws, &req.path))
        }
        "/v1/fs/write" => {
            #[derive(Deserialize)]
            struct Req {
                workspace: String,
                path: String,
                content: String,
            }
            let req: Req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(files::write_file_at(&ws, &req.path, &req.content))
        }
        "/v1/search" => {
            #[derive(Deserialize)]
            struct Req {
                workspace: String,
                query: String,
                #[serde(default)]
                path: Option<String>,
                #[serde(default)]
                max_results: Option<usize>,
                #[serde(default)]
                rank: Option<SearchRank>,
            }
            let req: Req = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(search::search_files_at(
                &ws,
                &req.query,
                req.path.as_deref(),
                req.max_results,
                req.rank,
            ))
        }
        other if other.starts_with("/v1/git/") => {
            super::local_http_git::handle_git_route(agent, other, body)
        }
        _ => json_err(404, "not found"),
    }
}
