//! 异步双模 Git 与 Worktree 分发器（前景为远程 SSH 或 Tailscale 会话时透明代理至远端，否则跑本地 Git）。

use super::{
    BranchInfo, GhPullRequest, GitLogEntry, GitStatus, GitStatusEntry, WorktreeInfo,
    create_worktree, gh_pr_list, git_branches, git_checkout, git_commit, git_diff, git_log,
    git_stage, git_status, git_unstage, git_working_tree_diff, list_worktrees, prune_worktrees,
    remote, remove_worktree,
};
use crate::error::{HostError, HostResult};
use crate::state::tailscale_remote::client as ts_client;
use crate::state::{MinimalAgent, RemoteTarget};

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

async fn remote_target(agent: &MinimalAgent) -> Option<RemoteTarget> {
    crate::state::remote::foreground_remote_target_kind(agent).await
}

/// 异步双模查询 `git status`。
pub async fn git_status_async(agent: &MinimalAgent) -> HostResult<GitStatus> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_status(&host, password.as_deref(), &cwd).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_status(&endpoint, &cwd).await
            }
        };
    }
    let a = agent.clone();
    spawn_local(move || git_status(&a)).await
}

/// 异步双模读取工作区 Diff。
pub async fn git_diff_async(agent: &MinimalAgent, staged: Option<bool>) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_diff(&host, password.as_deref(), &cwd, staged).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_diff(&endpoint, &cwd, staged).await
            }
        };
    }
    let a = agent.clone();
    spawn_local(move || git_diff(&a, staged)).await
}

/// 异步双模读取工作区完整变更 Diff（含已暂存、未暂存与本地未追踪文本文件）。
pub async fn git_working_tree_diff_async(
    agent: &MinimalAgent,
    entries: &[GitStatusEntry],
) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_working_tree_diff(&host, password.as_deref(), &cwd).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_working_tree_diff(&endpoint, &cwd).await
            }
        };
    }
    let a = agent.clone();
    let owned = entries.to_vec();
    spawn_local(move || git_working_tree_diff(&a, &owned)).await
}

/// 异步双模读取 Git 提交日志。
pub async fn git_log_async(
    agent: &MinimalAgent,
    limit: Option<usize>,
) -> HostResult<Vec<GitLogEntry>> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_log(&host, password.as_deref(), &cwd, limit).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_log(&endpoint, &cwd, limit).await
            }
        };
    }
    let a = agent.clone();
    spawn_local(move || git_log(&a, limit)).await
}

/// 异步双模暂存路径。
pub async fn git_stage_async(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_stage(&host, password.as_deref(), &cwd, paths).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_stage(&endpoint, &cwd, paths).await
            }
        };
    }
    let a = agent.clone();
    let owned = paths.to_vec();
    spawn_local(move || git_stage(&a, &owned)).await
}

/// 异步双模取消暂存路径。
pub async fn git_unstage_async(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_unstage(&host, password.as_deref(), &cwd, paths).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_unstage(&endpoint, &cwd, paths).await
            }
        };
    }
    let a = agent.clone();
    let owned = paths.to_vec();
    spawn_local(move || git_unstage(&a, &owned)).await
}

/// 异步双模创建 Git 提交。
pub async fn git_commit_async(agent: &MinimalAgent, message: &str) -> HostResult<String> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_commit(&host, password.as_deref(), &cwd, message).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_commit(&endpoint, &cwd, message).await
            }
        };
    }
    let a = agent.clone();
    let msg = message.to_string();
    spawn_local(move || git_commit(&a, &msg)).await
}

/// 异步双模列举本地分支。
pub async fn git_branches_async(agent: &MinimalAgent) -> HostResult<Vec<BranchInfo>> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_branches(&host, password.as_deref(), &cwd).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_branches(&endpoint, &cwd).await
            }
        };
    }
    let a = agent.clone();
    spawn_local(move || git_branches(&a)).await
}

/// 异步双模切换检出分支。
pub async fn git_checkout_async(agent: &MinimalAgent, branch: &str) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_git_checkout(&host, password.as_deref(), &cwd, branch).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_checkout(&endpoint, &cwd, branch).await
            }
        };
    }
    let a = agent.clone();
    let b = branch.to_string();
    spawn_local(move || git_checkout(&a, &b)).await
}

/// 异步双模列举 Git worktrees。
pub async fn list_worktrees_async(agent: &MinimalAgent) -> HostResult<Vec<WorktreeInfo>> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_list_worktrees(&host, password.as_deref(), &cwd).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_list_worktrees(&endpoint, &cwd).await
            }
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
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => {
                remote::remote_create_worktree(&host, password.as_deref(), &cwd, name, branch, path)
                    .await
            }
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_create_worktree(&endpoint, &cwd, name, branch, path).await
            }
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
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => {
                remote::remote_remove_worktree(&host, password.as_deref(), &cwd, path, force).await
            }
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_remove_worktree(&endpoint, &cwd, path, force).await
            }
        };
    }
    let a = agent.clone();
    let p = path.to_string();
    spawn_local(move || remove_worktree(&a, &p, force)).await
}

/// 异步双模清理无效 worktree 登记。
pub async fn prune_worktrees_async(agent: &MinimalAgent) -> HostResult<()> {
    if let Some(target) = remote_target(agent).await {
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_prune_worktrees(&host, password.as_deref(), &cwd).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_prune_worktrees(&endpoint, &cwd).await
            }
        };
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
        return match target {
            RemoteTarget::Ssh {
                host,
                password,
                cwd,
            } => remote::remote_gh_pr_list(&host, password.as_deref(), &cwd, limit).await,
            RemoteTarget::TailscalePeer { endpoint, cwd } => {
                ts_client::git_prs(&endpoint, &cwd, limit).await
            }
        };
    }
    let a = agent.clone();
    spawn_local(move || gh_pr_list(&a, limit)).await
}
