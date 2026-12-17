//! Tailscale P2P HTTP RPC 客户端 —— 通过局域网/Tailnet 对端暴露的 `/v1/*` 端口直连读写工作区。

use serde::Serialize;
use serde::de::DeserializeOwned;
use zhuye_protocol::{RolloutRecord, SessionInfo};

use crate::domain::git_branch::BranchInfo;
use crate::domain::worktree::WorktreeInfo;
use crate::error::{HostError, HostResult};
use crate::services::connect::remote_ops::RemoteDirBrowseListing;
use crate::services::files::{DirListing, FileReadResult};
use crate::services::git::{GhPullRequest, GitLogEntry, GitStatus};
use crate::services::search::{FileSearchResult, SearchRank};
use crate::state::remote_target::TailscalePeerEndpoint;
use crate::tailscale_server::routes_meta::{SharedWorkspaceEntry, TailscalePeerIdentity};

pub(crate) fn encode_query_val(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn endpoint_url(ep: &TailscalePeerEndpoint, path: &str) -> String {
    format!("{}{}", ep.base_url.trim_end_matches('/'), path)
}

fn map_host_err<T>(res: Result<T, String>) -> HostResult<T> {
    res.map_err(|msg| HostError { msg })
}

async fn decode_response<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T, String> {
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取对端响应失败: {e}"))?;
    if !status.is_success() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(msg) = v.get("error").and_then(|e| e.as_str())
        {
            return Err(format!("对端返回 {}: {msg}", status.as_u16()));
        }
        return Err(format!("对端返回 HTTP {}: {text}", status.as_u16()));
    }
    serde_json::from_str(&text).map_err(|e| format!("解析对端 JSON 失败: {e}"))
}

async fn get_json<T: DeserializeOwned>(
    ep: &TailscalePeerEndpoint,
    path: &str,
) -> Result<T, String> {
    let client = crate::http_client::quick_8s();
    let mut req = client.get(endpoint_url(ep, path));
    if let Some(tok) = ep.auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("连接对端 {} 失败: {e}", ep.display_name))?;
    decode_response(resp).await
}

async fn post_json<B: Serialize, T: DeserializeOwned>(
    ep: &TailscalePeerEndpoint,
    path: &str,
    body: &B,
) -> Result<T, String> {
    let client = crate::http_client::shared_20s();
    let mut req = client.post(endpoint_url(ep, path)).json(body);
    if let Some(tok) = ep.auth_token.as_deref().filter(|t| !t.trim().is_empty()) {
        req = req.bearer_auth(tok);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("请求对端 {} 失败: {e}", ep.display_name))?;
    decode_response(resp).await
}

pub(crate) async fn fetch_identity(
    ep: &TailscalePeerEndpoint,
) -> Result<TailscalePeerIdentity, String> {
    get_json(ep, "/v1/identity").await
}

pub(crate) async fn fetch_workspaces(
    ep: &TailscalePeerEndpoint,
) -> Result<Vec<SharedWorkspaceEntry>, String> {
    get_json(ep, "/v1/workspaces").await
}

pub(crate) async fn browse_dirs(
    ep: &TailscalePeerEndpoint,
    path: Option<&str>,
) -> HostResult<RemoteDirBrowseListing> {
    let q = match path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => format!("/v1/fs/browse?path={}", encode_query_val(p)),
        None => "/v1/fs/browse".to_string(),
    };
    map_host_err(get_json(ep, &q).await)
}

pub(crate) async fn fs_list(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    path: Option<&str>,
    max_depth: Option<usize>,
) -> HostResult<DirListing> {
    map_host_err(
        post_json(
            ep,
            "/v1/fs/list",
            &serde_json::json!({
                "workspace": workspace,
                "path": path,
                "max_depth": max_depth,
            }),
        )
        .await,
    )
}

pub(crate) async fn fs_read(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    path: &str,
) -> HostResult<FileReadResult> {
    map_host_err(
        post_json(
            ep,
            "/v1/fs/read",
            &serde_json::json!({
                "workspace": workspace,
                "path": path,
            }),
        )
        .await,
    )
}

pub(crate) async fn fs_write(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    path: &str,
    content: &str,
) -> HostResult<String> {
    map_host_err(
        post_json(
            ep,
            "/v1/fs/write",
            &serde_json::json!({
                "workspace": workspace,
                "path": path,
                "content": content,
            }),
        )
        .await,
    )
}

pub(crate) async fn search_files(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    query: &str,
    path: Option<&str>,
    max_results: Option<usize>,
    rank: Option<SearchRank>,
) -> HostResult<FileSearchResult> {
    map_host_err(
        post_json(
            ep,
            "/v1/search",
            &serde_json::json!({
                "workspace": workspace,
                "query": query,
                "path": path,
                "max_results": max_results,
                "rank": rank,
            }),
        )
        .await,
    )
}

pub(crate) async fn git_status(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
) -> HostResult<GitStatus> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/status",
            &serde_json::json!({ "workspace": workspace }),
        )
        .await,
    )
}

pub(crate) async fn git_diff(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    staged: Option<bool>,
) -> HostResult<String> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/diff",
            &serde_json::json!({ "workspace": workspace, "staged": staged }),
        )
        .await,
    )
}

pub(crate) async fn git_working_tree_diff(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
) -> HostResult<String> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/working-diff",
            &serde_json::json!({ "workspace": workspace }),
        )
        .await,
    )
}

pub(crate) async fn git_log(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GitLogEntry>> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/log",
            &serde_json::json!({ "workspace": workspace, "limit": limit }),
        )
        .await,
    )
}

pub(crate) async fn git_stage(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    paths: &[String],
) -> HostResult<()> {
    let _: () = map_host_err(
        post_json(
            ep,
            "/v1/git/stage",
            &serde_json::json!({ "workspace": workspace, "paths": paths }),
        )
        .await,
    )?;
    Ok(())
}

pub(crate) async fn git_unstage(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    paths: &[String],
) -> HostResult<()> {
    let _: () = map_host_err(
        post_json(
            ep,
            "/v1/git/unstage",
            &serde_json::json!({ "workspace": workspace, "paths": paths }),
        )
        .await,
    )?;
    Ok(())
}

pub(crate) async fn git_commit(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    message: &str,
) -> HostResult<String> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/commit",
            &serde_json::json!({ "workspace": workspace, "message": message }),
        )
        .await,
    )
}

pub(crate) async fn git_branches(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
) -> HostResult<Vec<BranchInfo>> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/branches",
            &serde_json::json!({ "workspace": workspace }),
        )
        .await,
    )
}

pub(crate) async fn git_checkout(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    branch: &str,
) -> HostResult<()> {
    let _: () = map_host_err(
        post_json(
            ep,
            "/v1/git/checkout",
            &serde_json::json!({ "workspace": workspace, "branch": branch }),
        )
        .await,
    )?;
    Ok(())
}

pub(crate) async fn git_list_worktrees(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
) -> HostResult<Vec<WorktreeInfo>> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/worktrees",
            &serde_json::json!({ "workspace": workspace }),
        )
        .await,
    )
}

pub(crate) async fn git_create_worktree(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/worktrees/create",
            &serde_json::json!({
                "workspace": workspace,
                "name": name,
                "branch": branch,
                "path": path,
            }),
        )
        .await,
    )
}

pub(crate) async fn git_remove_worktree(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    path: &str,
    force: bool,
) -> HostResult<()> {
    let _: () = map_host_err(
        post_json(
            ep,
            "/v1/git/worktrees/remove",
            &serde_json::json!({
                "workspace": workspace,
                "path": path,
                "force": force,
            }),
        )
        .await,
    )?;
    Ok(())
}

pub(crate) async fn git_prune_worktrees(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
) -> HostResult<()> {
    let _: () = map_host_err(
        post_json(
            ep,
            "/v1/git/worktrees/prune",
            &serde_json::json!({ "workspace": workspace }),
        )
        .await,
    )?;
    Ok(())
}

pub(crate) async fn git_prs(
    ep: &TailscalePeerEndpoint,
    workspace: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GhPullRequest>> {
    map_host_err(
        post_json(
            ep,
            "/v1/git/prs",
            &serde_json::json!({ "workspace": workspace, "limit": limit }),
        )
        .await,
    )
}

pub(crate) async fn list_sessions(
    ep: &TailscalePeerEndpoint,
    workspace: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> HostResult<Vec<SessionInfo>> {
    let mut params = Vec::new();
    if let Some(ws) = workspace.filter(|s| !s.is_empty()) {
        params.push(format!("workspace={}", encode_query_val(ws)));
    }
    if let Some(l) = limit {
        params.push(format!("limit={l}"));
    }
    if let Some(o) = offset {
        params.push(format!("offset={o}"));
    }
    let path = if params.is_empty() {
        "/v1/sessions".to_string()
    } else {
        format!("/v1/sessions?{}", params.join("&"))
    };
    map_host_err(get_json(ep, &path).await)
}

pub(crate) async fn replay_records(
    ep: &TailscalePeerEndpoint,
    sid: &str,
) -> HostResult<Vec<RolloutRecord>> {
    let path = format!("/v1/sessions/{}/records", encode_query_val(sid));
    map_host_err(get_json(ep, &path).await)
}
