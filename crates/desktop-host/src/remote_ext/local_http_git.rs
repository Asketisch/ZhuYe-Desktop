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
            let safe_base = match resolve_allowed_worktree_base(&ws, r.path.as_deref()) {
                Ok(p) => p,
                Err(e) => return e,
            };
            map_host(git::create_worktree_at(
                &ws,
                &r.name,
                r.branch.as_deref(),
                safe_base.as_deref(),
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
            if let Err(e) = ensure_registered_isolated_worktree(&ws, &r.path) {
                return e;
            }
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

fn canonicalize_with_existing_ancestor(path: &std::path::Path) -> Option<std::path::PathBuf> {
    for ancestor in path.ancestors() {
        if std::fs::symlink_metadata(ancestor).is_ok() {
            let canon = std::fs::canonicalize(ancestor).ok()?;
            let suffix = path.strip_prefix(ancestor).ok()?;
            return Some(if suffix.as_os_str().is_empty() {
                canon
            } else {
                canon.join(suffix)
            });
        }
    }
    None
}

/// 校验远程创建 worktree 的父目录：仅允许 `None`、仓库默认兄妹目录 `<repo>-worktrees` 或仓库目录之内（禁 `..` 与任意外部路径）。
pub(super) fn resolve_allowed_worktree_base(
    ws: &std::path::Path,
    raw_path: Option<&str>,
) -> Result<Option<String>, (u16, String)> {
    let Some(raw) = raw_path
        .map(|s| s.trim_matches(['\r', '\n', '\0']).trim())
        .filter(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let p = std::path::Path::new(raw);
    if p.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(json_err(403, "worktree path must not contain '..'"));
    }
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        ws.join(p)
    };
    let Some(canon_target) = canonicalize_with_existing_ancestor(&joined) else {
        return Err(json_err(400, "cannot resolve worktree base directory"));
    };
    let canon_ws = std::fs::canonicalize(ws).map_err(|e| json_err(400, &e.to_string()))?;
    let default_wt = crate::domain::worktree::default_worktree_dir(&canon_ws).ok();
    let allowed = canon_target.starts_with(&canon_ws)
        || default_wt
            .as_deref()
            .is_some_and(|base| canon_target.starts_with(base));
    if !allowed {
        return Err(json_err(
            403,
            "worktree base directory must be inside repository or default sibling worktrees dir",
        ));
    }
    Ok(Some(canon_target.display().to_string()))
}

fn ensure_registered_isolated_worktree(
    ws: &std::path::Path,
    raw_path: &str,
) -> Result<(), (u16, String)> {
    let target = std::path::Path::new(raw_path.trim());
    let list = git::list_worktrees_at(ws).map_err(|e| json_err(400, &e.msg))?;
    let matched = list
        .into_iter()
        .any(|w| w.isolated && crate::workspace::same_path(std::path::Path::new(&w.path), target));
    if !matched {
        return Err(json_err(
            403,
            "worktree path is not a registered isolated worktree of this repository",
        ));
    }
    Ok(())
}
