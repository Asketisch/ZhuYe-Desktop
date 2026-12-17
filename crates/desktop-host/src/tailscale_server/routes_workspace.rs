//! Tailscale P2P 工作区、源码检索、Git 与会话查询路由。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_protocol::ThreadId;

use super::auth::percent_decode;
use super::routes_meta::json_err;
use crate::error::HostResult;
use crate::services::search::SearchRank;
use crate::services::{files, git, search, sessions};
use crate::state::MinimalAgent;

#[derive(Deserialize)]
struct WorkspaceListReq {
    workspace: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    max_depth: Option<usize>,
}

#[derive(Deserialize)]
struct WorkspaceFileReq {
    workspace: String,
    path: String,
}

#[derive(Deserialize)]
struct WorkspaceWriteReq {
    workspace: String,
    path: String,
    content: String,
}

#[derive(Deserialize)]
struct WorkspaceSearchReq {
    workspace: String,
    query: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    max_results: Option<usize>,
    #[serde(default)]
    rank: Option<SearchRank>,
}

#[derive(Deserialize)]
struct WorkspaceOnlyReq {
    workspace: String,
}

#[derive(Deserialize)]
struct GitDiffReq {
    workspace: String,
    #[serde(default)]
    staged: Option<bool>,
}

#[derive(Deserialize)]
struct GitLimitReq {
    workspace: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct GitPathsReq {
    workspace: String,
    #[serde(default)]
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct GitCommitReq {
    workspace: String,
    message: String,
}

#[derive(Deserialize)]
struct GitBranchReq {
    workspace: String,
    branch: String,
}

#[derive(Deserialize)]
struct WorktreeCreateReq {
    workspace: String,
    name: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Deserialize)]
struct WorktreeRemoveReq {
    workspace: String,
    path: String,
    #[serde(default)]
    force: bool,
}

fn require_workspace(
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
    let trimmed = raw_ws.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(json_err(400, "invalid workspace path"));
    }
    match std::fs::canonicalize(Path::new(trimmed)) {
        Ok(p) if p.is_dir() => Ok(p),
        Ok(_) => Err(json_err(
            400,
            &format!("workspace is not a directory: {trimmed}"),
        )),
        Err(e) => Err(json_err(404, &format!("workspace not found: {e}"))),
    }
}

fn parse_body<T: for<'de> Deserialize<'de>>(body: &[u8]) -> Result<T, (u16, String)> {
    serde_json::from_slice(body).map_err(|e| json_err(400, &format!("invalid JSON body: {e}")))
}

fn map_host<T: Serialize>(res: HostResult<T>) -> (u16, String) {
    match res {
        Ok(v) => (
            200,
            serde_json::to_string(&v).unwrap_or_else(|_| "null".to_string()),
        ),
        Err(e) => json_err(400, &e.msg),
    }
}

/// 分发 `/v1/{fs,search,git,sessions}*` 工作区数据路由。
pub(crate) async fn handle_workspace_route(
    agent: &MinimalAgent,
    method: &str,
    path: &str,
    query: &HashMap<String, String>,
    body: &[u8],
) -> Option<(u16, String)> {
    if method == "GET" && path == "/v1/sessions" {
        if !agent.remote_config().share_workspaces {
            return Some(json_err(
                403,
                "workspace sharing is disabled on this device",
            ));
        }
        let ws = query
            .get("workspace")
            .map(String::as_str)
            .filter(|s| !s.is_empty());
        let limit = query.get("limit").and_then(|s| s.parse::<usize>().ok());
        let offset = query.get("offset").and_then(|s| s.parse::<usize>().ok());
        return Some(map_host(sessions::list_sessions(ws, limit, offset)));
    }
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/v1/sessions/")
        && let Some(raw_sid) = rest.strip_suffix("/records")
    {
        if !agent.remote_config().share_workspaces {
            return Some(json_err(
                403,
                "workspace sharing is disabled on this device",
            ));
        }
        let sid_str = percent_decode(raw_sid);
        let Ok(sid) = ThreadId::parse_str(&sid_str) else {
            return Some(json_err(400, "invalid session id"));
        };
        let res = sessions::replay_session_records(sid).await;
        return Some(map_host(res));
    }

    if method != "POST" {
        return None;
    }

    Some(match path {
        "/v1/fs/list" => {
            let req: WorkspaceListReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return Some(err),
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return Some(err),
            };
            map_host(files::list_dir_at(&ws, req.path.as_deref(), req.max_depth))
        }
        "/v1/fs/read" => {
            let req: WorkspaceFileReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return Some(err),
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return Some(err),
            };
            map_host(files::read_file_at(&ws, &req.path))
        }
        "/v1/fs/write" => {
            let req: WorkspaceWriteReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return Some(err),
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return Some(err),
            };
            map_host(files::write_file_at(&ws, &req.path, &req.content))
        }
        "/v1/search" => {
            let req: WorkspaceSearchReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return Some(err),
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return Some(err),
            };
            map_host(search::search_files_at(
                &ws,
                &req.query,
                req.path.as_deref(),
                req.max_results,
                req.rank,
            ))
        }
        other if other.starts_with("/v1/git/") => handle_git_route(agent, other, body),
        _ => return None,
    })
}

fn handle_git_route(agent: &MinimalAgent, path: &str, body: &[u8]) -> (u16, String) {
    match path {
        "/v1/git/status" => {
            let req: WorkspaceOnlyReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_status_at(&ws))
        }
        "/v1/git/diff" => {
            let req: GitDiffReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_diff_at(&ws, req.staged))
        }
        "/v1/git/working-diff" => {
            let req: WorkspaceOnlyReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_full_working_tree_diff_at(&ws))
        }
        "/v1/git/log" => {
            let req: GitLimitReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_log_at(&ws, req.limit))
        }
        "/v1/git/stage" => {
            let req: GitPathsReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_stage_at(&ws, &req.paths))
        }
        "/v1/git/unstage" => {
            let req: GitPathsReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_unstage_at(&ws, &req.paths))
        }
        "/v1/git/commit" => {
            let req: GitCommitReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_commit_at(&ws, &req.message))
        }
        "/v1/git/branches" => {
            let req: WorkspaceOnlyReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_branches_at(&ws))
        }
        "/v1/git/checkout" => {
            let req: GitBranchReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::git_checkout_at(&ws, &req.branch))
        }
        "/v1/git/worktrees" => {
            let req: WorkspaceOnlyReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::list_worktrees_at(&ws))
        }
        "/v1/git/worktrees/create" => {
            let req: WorktreeCreateReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::create_worktree_at(
                &ws,
                &req.name,
                req.branch.as_deref(),
                req.path.as_deref(),
            ))
        }
        "/v1/git/worktrees/remove" => {
            let req: WorktreeRemoveReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::remove_worktree_at(&ws, &req.path, req.force))
        }
        "/v1/git/worktrees/prune" => {
            let req: WorkspaceOnlyReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, true) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::prune_worktrees_at(&ws))
        }
        "/v1/git/prs" => {
            let req: GitLimitReq = match parse_body(body) {
                Ok(v) => v,
                Err(err) => return err,
            };
            let ws = match require_workspace(agent, &req.workspace, false) {
                Ok(w) => w,
                Err(err) => return err,
            };
            map_host(git::gh_pr_list_at(&ws, req.limit))
        }
        _ => json_err(404, "unknown git route"),
    }
}
