//! 异步双模 Git 与 Worktree 分发器（前景为远程 SSH 或 Tailscale 会话时经 `remote_ext` 透明委派至 Sidecar）。

use super::{
    BranchInfo, GhPullRequest, GitLogEntry, GitStatus, GitStatusEntry, WorktreeInfo,
    create_worktree, gh_pr_list, git_branches, git_checkout, git_commit, git_diff, git_log,
    git_stage, git_status, git_unstage, git_working_tree_diff, list_worktrees, prune_worktrees,
    remote, remove_worktree,
};
use zhuye_remote_ipc::WorkspaceRpcKind;

use crate::error::{HostError, HostResult};
use crate::remote_ext::call_workspace_rpc;
use crate::state::MinimalAgent;
use crate::state::remote_target::RemoteTargetRef;

async fn spawn_local<T, F>(f: F) -> HostResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> HostResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| HostError {
            msg: format!("git task aborted: {e}"),
        })?
}

async fn remote_target(agent: &MinimalAgent) -> Option<RemoteTargetRef> {
    crate::state::remote::foreground_remote_target_kind(agent).await
}

async fn dispatch_ts_void(
    agent: &MinimalAgent,
    target: &RemoteTargetRef,
    kind: WorkspaceRpcKind,
) -> HostResult<()> {
    let _: serde_json::Value =
        call_workspace_rpc(agent, &target.host_key, &target.cwd, kind).await?;
    Ok(())
}

/// 异步双模查询 `git status`。
pub async fn git_status_async(agent: &MinimalAgent) -> HostResult<GitStatus> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitStatus,
            )
            .await
        } else {
            remote::remote_git_status(agent, &target.host_key, &target.cwd).await
        };
    }
    let a = agent.clone();
    spawn_local(move || git_status(&a)).await
}

/// 异步双模读取工作区 Diff。
pub async fn git_diff_async(agent: &MinimalAgent, staged: Option<bool>) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitDiff { staged },
            )
            .await
        } else {
            remote::remote_git_diff(agent, &target.host_key, &target.cwd, staged).await
        };
    }
    let a = agent.clone();
    spawn_local(move || git_diff(&a, staged)).await
}

/// 异步双模读取工作区完整变更 Diff。
pub async fn git_working_tree_diff_async(
    agent: &MinimalAgent,
    entries: &[GitStatusEntry],
) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitWorkingDiff,
            )
            .await
        } else {
            remote::remote_git_working_tree_diff(agent, &target.host_key, &target.cwd).await
        };
    }
    let a = agent.clone();
    let owned = entries.to_vec();
    spawn_local(move || git_working_tree_diff(&a, &owned)).await
}

/// 异步双模读取工作区未暂存 Diff（本地含未追踪文本文件合成补丁；远端回落未暂存 `git diff` 保持线格式兼容）。
pub async fn git_unstaged_diff_async(
    agent: &MinimalAgent,
    entries: &[GitStatusEntry],
) -> HostResult<String> {
    if remote_target(agent).await.is_some() {
        return git_diff_async(agent, Some(false)).await;
    }
    let a = agent.clone();
    let owned = entries.to_vec();
    spawn_local(move || super::git_unstaged_diff(&a, &owned)).await
}

/// 异步双模读取 Git 提交日志。
pub async fn git_log_async(
    agent: &MinimalAgent,
    limit: Option<usize>,
) -> HostResult<Vec<GitLogEntry>> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitLog { limit },
            )
            .await
        } else {
            remote::remote_git_log(agent, &target.host_key, &target.cwd, limit).await
        };
    }
    let a = agent.clone();
    spawn_local(move || git_log(&a, limit)).await
}

/// 异步双模暂存路径。
pub async fn git_stage_async(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            dispatch_ts_void(
                agent,
                &target,
                WorkspaceRpcKind::GitStage {
                    paths: paths.to_vec(),
                },
            )
            .await
        } else {
            remote::remote_git_stage(agent, &target.host_key, &target.cwd, paths).await
        };
    }
    let a = agent.clone();
    let owned = paths.to_vec();
    spawn_local(move || git_stage(&a, &owned)).await
}

/// 异步双模取消暂存路径。
pub async fn git_unstage_async(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            dispatch_ts_void(
                agent,
                &target,
                WorkspaceRpcKind::GitUnstage {
                    paths: paths.to_vec(),
                },
            )
            .await
        } else {
            remote::remote_git_unstage(agent, &target.host_key, &target.cwd, paths).await
        };
    }
    let a = agent.clone();
    let owned = paths.to_vec();
    spawn_local(move || git_unstage(&a, &owned)).await
}

/// 异步双模创建 Git 提交。
pub async fn git_commit_async(agent: &MinimalAgent, message: &str) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitCommit {
                    message: message.to_string(),
                },
            )
            .await
        } else {
            remote::remote_git_commit(agent, &target.host_key, &target.cwd, message).await
        };
    }
    let a = agent.clone();
    let msg = message.to_string();
    spawn_local(move || git_commit(&a, &msg)).await
}

/// 异步双模列举本地分支。
pub async fn git_branches_async(agent: &MinimalAgent) -> HostResult<Vec<BranchInfo>> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitBranches,
            )
            .await
        } else {
            remote::remote_git_branches(agent, &target.host_key, &target.cwd).await
        };
    }
    let a = agent.clone();
    spawn_local(move || git_branches(&a)).await
}

/// 异步双模切换检出分支。
pub async fn git_checkout_async(agent: &MinimalAgent, branch: &str) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            dispatch_ts_void(
                agent,
                &target,
                WorkspaceRpcKind::GitCheckout {
                    branch: branch.to_string(),
                },
            )
            .await
        } else {
            remote::remote_git_checkout(agent, &target.host_key, &target.cwd, branch).await
        };
    }
    let a = agent.clone();
    let b = branch.to_string();
    spawn_local(move || git_checkout(&a, &b)).await
}

/// 异步双模列举 Git worktrees。
pub async fn list_worktrees_async(agent: &MinimalAgent) -> HostResult<Vec<WorktreeInfo>> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitWorktreesList,
            )
            .await
        } else {
            remote::remote_list_worktrees(agent, &target.host_key, &target.cwd).await
        };
    }
    let a = agent.clone();
    spawn_local(move || list_worktrees(&a)).await
}

/// 异步双模创建 Git worktree。
pub async fn create_worktree_async(
    agent: &MinimalAgent,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            call_workspace_rpc(
                agent,
                &target.host_key,
                &target.cwd,
                WorkspaceRpcKind::GitWorktreeCreate {
                    name: name.to_string(),
                    branch: branch.map(ToOwned::to_owned),
                    path: path.map(ToOwned::to_owned),
                },
            )
            .await
        } else {
            remote::remote_create_worktree(agent, &target.host_key, &target.cwd, name, branch, path)
                .await
        };
    }
    let a = agent.clone();
    let n = name.to_string();
    let b = branch.map(ToOwned::to_owned);
    let p = path.map(ToOwned::to_owned);
    spawn_local(move || create_worktree(&a, &n, b.as_deref(), p.as_deref())).await
}

/// 异步双模移除 Git worktree。
pub async fn remove_worktree_async(
    agent: &MinimalAgent,
    path: &str,
    force: bool,
) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return if target.is_tailscale {
            dispatch_ts_void(
                agent,
                &target,
                WorkspaceRpcKind::GitWorktreeRemove {
                    path: path.to_string(),
                    force,
                },
            )
            .await
        } else {
            remote::remote_remove_worktree(agent, &target.host_key, &target.cwd, path, force).await
        };
    }
    let a = agent.clone();
    let p = path.to_string();
    spawn_local(move || remove_worktree(&a, &p, force)).await
}

/// 异步双模清理无效 worktree 登记。
pub async fn prune_worktrees_async(agent: &MinimalAgent) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        // 修复原因：WorkspaceRpcKind 尚未定义 Tailscale 对应变体，避免将 ts host_key 误传入 SSH 分支。
        if target.is_tailscale {
            return Err(HostError {
                msg: "Tailscale 远端暂不支持清理 worktree".into(),
            });
        }
        return remote::remote_prune_worktrees(agent, &target.host_key, &target.cwd).await;
    }
    let a = agent.clone();
    spawn_local(move || prune_worktrees(&a)).await
}

/// 异步双模列举打开中的 GitHub PR。
pub async fn gh_pr_list_async(
    agent: &MinimalAgent,
    limit: Option<usize>,
) -> HostResult<Vec<GhPullRequest>> {
    if let Some(target) = remote_target(agent).await {
        // 修复原因：WorkspaceRpcKind 尚未定义 Tailscale 对应变体，避免将 ts host_key 误传入 SSH 分支。
        if target.is_tailscale {
            return Err(HostError {
                msg: "Tailscale 远端暂不支持列举 GitHub PR".into(),
            });
        }
        return remote::remote_gh_pr_list(agent, &target.host_key, &target.cwd, limit).await;
    }
    let a = agent.clone();
    spawn_local(move || gh_pr_list(&a, limit)).await
}
