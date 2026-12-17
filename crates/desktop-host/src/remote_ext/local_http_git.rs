//! P2P 入站 Git 与 Worktree 路由处理器。

use serde::Deserialize;

use super::local_http_rpc::{json_err, map_host, parse_body, require_workspace};
use crate::services::git;
use crate::state::MinimalAgent;

pub(super) fn handle_git_route(agent: &MinimalAgent, path: &str, body: &[u8]) -> (u16, String) {
    #[derive(Deserialize)]
    struct WsReq {
        workspace: String,
    }
    #[derive(Deserialize)]
    struct DiffReq {
        workspace: String,
        #[serde(default)]
        staged: Option<bool>,
    }
    #[derive(Deserialize)]
    struct LimitReq {
        workspace: String,
        #[serde(default)]
        limit: Option<usize>,
    }
    #[derive(Deserialize)]
    struct PathsReq {
        workspace: String,
        #[serde(default)]
        paths: Vec<String>,
    }
    #[derive(Deserialize)]
    struct CommitReq {
        workspace: String,
        message: String,
    }
    #[derive(Deserialize)]
    struct BranchReq {
        workspace: String,
        branch: String,
    }
    #[derive(Deserialize)]
    struct WtCreateReq {
        workspace: String,
        name: String,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        path: Option<String>,
    }
    #[derive(Deserialize)]
    struct WtRemoveReq {
        workspace: String,
        path: String,
        #[serde(default)]
        force: bool,
    }

    match path {
        "/v1/git/status" => {
            let r: WsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_status_at(&ws))
        }
        "/v1/git/diff" => {
            let r: DiffReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_diff_at(&ws, r.staged))
        }
        "/v1/git/working-diff" => {
            let r: WsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_full_working_tree_diff_at(&ws))
        }
        "/v1/git/log" => {
            let r: LimitReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_log_at(&ws, r.limit))
        }
        "/v1/git/stage" => {
            let r: PathsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_stage_at(&ws, &r.paths))
        }
        "/v1/git/unstage" => {
            let r: PathsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_unstage_at(&ws, &r.paths))
        }
        "/v1/git/commit" => {
            let r: CommitReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_commit_at(&ws, &r.message))
        }
        "/v1/git/branches" => {
            let r: WsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_branches_at(&ws))
        }
        "/v1/git/checkout" => {
            let r: BranchReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::git_checkout_at(&ws, &r.branch))
        }
        "/v1/git/worktrees" => {
            let r: WsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::list_worktrees_at(&ws))
        }
        "/v1/git/worktrees/create" => {
            let r: WtCreateReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::create_worktree_at(
                &ws,
                &r.name,
                r.branch.as_deref(),
                r.path.as_deref(),
            ))
        }
        "/v1/git/worktrees/remove" => {
            let r: WtRemoveReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::remove_worktree_at(&ws, &r.path, r.force))
        }
        "/v1/git/worktrees/prune" => {
            let r: WsReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, true) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::prune_worktrees_at(&ws))
        }
        "/v1/git/prs" => {
            let r: LimitReq = match parse_body(body) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let ws = match require_workspace(agent, &r.workspace, false) {
                Ok(w) => w,
                Err(e) => return e,
            };
            map_host(git::gh_pr_list_at(&ws, r.limit))
        }
        _ => json_err(404, "unknown git route"),
    }
}
