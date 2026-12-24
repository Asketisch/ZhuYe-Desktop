//! Git 集成服务 —— status / diff / log / stage / unstage / commit / branches / worktrees / PR。

mod async_ops;
mod diff_stat;
pub(crate) mod local_at;
mod remote;
mod status;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use crate::domain::git_branch::BranchInfo;
pub use crate::domain::worktree::WorktreeInfo;
pub use async_ops::{
    create_worktree_async, gh_pr_list_async, git_branches_async, git_checkout_async,
    git_commit_async, git_diff_async, git_log_async, git_stage_async, git_status_async,
    git_unstage_async, git_unstaged_diff_async, git_working_tree_diff_async, list_worktrees_async,
    prune_worktrees_async, remove_worktree_async,
};
pub use diff_stat::{
    git_unstaged_diff, git_unstaged_diff_at, git_working_tree_diff, git_working_tree_diff_at,
};
pub(crate) use local_at::run_git_at;
pub use local_at::{
    create_worktree_at, gh_pr_list_at, git_branches_at, git_checkout_at, git_commit_at,
    git_diff_at, git_full_working_tree_diff_at, git_log_at, git_stage_at, git_status_at,
    git_unstage_at, list_worktrees_at, prune_worktrees_at, remove_worktree_at,
};
pub(crate) use status::parse_status_z;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitStatusEntry {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub old_path: Option<String>,
    #[serde(default)]
    pub added: usize,
    #[serde(default)]
    pub removed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub entries: Vec<GitStatusEntry>,
    pub raw: String,
    pub is_repo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitLogEntry {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub timestamp: i64,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhPullRequest {
    pub number: u64,
    pub title: String,
    pub head_ref: String,
    pub author: String,
    pub updated_at: String,
    pub url: String,
    pub draft: bool,
}

fn worktree_repo(agent: &MinimalAgent) -> HostResult<PathBuf> {
    Ok(agent.workspace())
}

/// 列出仓库的 linked worktrees。
pub fn list_worktrees(agent: &MinimalAgent) -> HostResult<Vec<WorktreeInfo>> {
    let repo = worktree_repo(agent)?;
    list_worktrees_at(&repo)
}

/// 创建 linked worktree。
pub fn create_worktree(
    agent: &MinimalAgent,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    let repo = worktree_repo(agent)?;
    create_worktree_at(&repo, name, branch, path)
}

/// 删除 linked worktree。
pub fn remove_worktree(agent: &MinimalAgent, path: &str, force: bool) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    remove_worktree_at(&repo, path, force)
}

/// 清理失效的 worktree 行政登记。
pub fn prune_worktrees(agent: &MinimalAgent) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    prune_worktrees_at(&repo)
}

/// 查询当前工作区的 `git status`。
pub fn git_status(agent: &MinimalAgent) -> HostResult<GitStatus> {
    git_status_at(&agent.workspace())
}

/// 读取当前工作区 unified diff 文本。
pub fn git_diff(agent: &MinimalAgent, staged: Option<bool>) -> HostResult<String> {
    git_diff_at(&agent.workspace(), staged)
}

pub(crate) fn parse_git_log_output(stdout: &str) -> Vec<GitLogEntry> {
    let mut entries = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split('\u{1f}').collect();
        if parts.len() < 5 {
            continue;
        }
        let ts: i64 = parts[3].parse().unwrap_or(0);
        entries.push(GitLogEntry {
            hash: parts[0].to_string(),
            short_hash: parts[1].to_string(),
            author: parts[2].to_string(),
            timestamp: ts,
            subject: parts[4].to_string(),
        });
    }
    entries
}

/// 读取最近 N 条 git 提交日志。
pub fn git_log(agent: &MinimalAgent, limit: Option<usize>) -> HostResult<Vec<GitLogEntry>> {
    git_log_at(&agent.workspace(), limit)
}

/// stage 文件；`paths` 为空时相当于 `git add --all`。
pub fn git_stage(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    git_stage_at(&agent.workspace(), paths)
}

/// unstage 文件；`paths` 为空时相当于全量 `git reset HEAD`。
pub fn git_unstage(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    git_unstage_at(&agent.workspace(), paths)
}

/// 执行 `git commit -m <message>`，返回短 hash。
pub fn git_commit(agent: &MinimalAgent, message: &str) -> HostResult<String> {
    git_commit_at(&agent.workspace(), message)
}

/// 列出仓库本地分支。
pub fn git_branches(agent: &MinimalAgent) -> HostResult<Vec<BranchInfo>> {
    let repo = worktree_repo(agent)?;
    git_branches_at(&repo)
}

/// 切换当前检出的分支。
pub fn git_checkout(agent: &MinimalAgent, branch: &str) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    git_checkout_at(&repo, branch)
}

pub(crate) fn parse_gh_pr_json(stdout: &[u8]) -> HostResult<Vec<GhPullRequest>> {
    #[derive(serde::Deserialize)]
    #[allow(non_snake_case)]
    struct RawPr {
        number: u64,
        title: String,
        headRefName: String,
        author: Option<RawAuthor>,
        updatedAt: String,
        url: String,
        isDraft: bool,
    }
    #[derive(serde::Deserialize)]
    struct RawAuthor {
        login: String,
    }
    let raw: Vec<RawPr> = serde_json::from_slice(stdout).map_err(|e| HostError {
        msg: format!("parse gh output: {e}"),
    })?;
    Ok(raw
        .into_iter()
        .map(|pr| GhPullRequest {
            number: pr.number,
            title: pr.title,
            head_ref: pr.headRefName,
            author: pr.author.map(|a| a.login).unwrap_or_default(),
            updated_at: pr.updatedAt,
            url: pr.url,
            draft: pr.isDraft,
        })
        .collect())
}

/// 调用 `gh pr list` 列出当前仓库打开中的 GitHub PR。
pub fn gh_pr_list(agent: &MinimalAgent, limit: Option<usize>) -> HostResult<Vec<GhPullRequest>> {
    let cwd = worktree_repo(agent)?;
    gh_pr_list_at(&cwd, limit)
}
