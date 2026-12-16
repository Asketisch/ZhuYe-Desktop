//! Git 集成服务 —— status / diff / log / stage / unstage / commit / branches / worktrees / PR。

mod async_ops;
mod diff_stat;
mod remote;
mod status;

use std::path::PathBuf;
use std::process::Command as StdCommand;

use diff_stat::populate_local_status_stats;
use serde::{Deserialize, Serialize};
use status::parse_status_z;

pub use crate::domain::git_branch::BranchInfo;
pub use crate::domain::worktree::WorktreeInfo;
pub use async_ops::{
    create_worktree_async, gh_pr_list_async, git_branches_async, git_checkout_async,
    git_commit_async, git_diff_async, git_log_async, git_stage_async, git_status_async,
    git_unstage_async, git_working_tree_diff_async, list_worktrees_async, prune_worktrees_async,
    remove_worktree_async,
};
pub use diff_stat::git_working_tree_diff;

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

#[derive(Debug, Clone, Serialize)]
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

fn same_worktree_path(a: &str, b: &std::path::Path) -> bool {
    let a_path = std::path::Path::new(a);
    match (std::fs::canonicalize(a_path), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a_path == b,
    }
}

/// 列出仓库的 linked worktrees。
pub fn list_worktrees(agent: &MinimalAgent) -> HostResult<Vec<WorktreeInfo>> {
    let repo = worktree_repo(agent)?;
    Ok(crate::domain::worktree::worktree_list(&repo).unwrap_or_default())
}

/// 创建 linked worktree。
pub fn create_worktree(
    agent: &MinimalAgent,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    let repo = worktree_repo(agent)?;
    let created =
        crate::domain::worktree::worktree_add(&repo, name, branch, path.map(std::path::Path::new))
            .map_err(|e| HostError {
                msg: format!("{e}"),
            })?;
    let list = crate::domain::worktree::worktree_list(&repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })?;
    list.into_iter()
        .find(|w| same_worktree_path(&w.path, &created))
        .ok_or_else(|| HostError {
            msg: format!("worktree 已创建但未出现在列表: {}", created.display()),
        })
}

/// 删除 linked worktree。
pub fn remove_worktree(agent: &MinimalAgent, path: &str, force: bool) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    crate::domain::worktree::worktree_remove(&repo, std::path::Path::new(path), force).map_err(
        |e| HostError {
            msg: format!("{e}"),
        },
    )
}

/// 清理失效的 worktree 行政登记。
pub fn prune_worktrees(agent: &MinimalAgent) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    crate::domain::worktree::worktree_prune(&repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

fn run_git(agent: &MinimalAgent, args: &[&str]) -> HostResult<std::process::Output> {
    let cwd = agent.workspace();
    let mut cmd = StdCommand::new("git");
    crate::win_process::apply_windows_no_window_std(&mut cmd);
    cmd.current_dir(&cwd)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .output()
        .map_err(|e| HostError {
            msg: format!("spawn git: {e}"),
        })
}

/// 查询当前工作区的 `git status`。
pub fn git_status(agent: &MinimalAgent) -> HostResult<GitStatus> {
    // 合并原先三次串行子进程调用（rev-parse + status + status -z）为单次 porcelain-z 查询。
    let paths_out = run_git(agent, &["status", "--porcelain=v1", "--branch", "-z"])?;
    if !paths_out.status.success() {
        return Ok(GitStatus {
            branch: None,
            upstream: None,
            ahead: 0,
            behind: 0,
            entries: Vec::new(),
            raw: String::new(),
            is_repo: false,
        });
    }
    let (branch, upstream, ahead, behind, mut entries) = parse_status_z(&paths_out.stdout);
    populate_local_status_stats(agent, &mut entries);
    let raw = String::from_utf8_lossy(&paths_out.stdout).replace('\0', "\n");
    Ok(GitStatus {
        branch,
        upstream,
        ahead,
        behind,
        entries,
        raw,
        is_repo: true,
    })
}

/// 读取当前工作区 unified diff 文本。
pub fn git_diff(agent: &MinimalAgent, staged: Option<bool>) -> HostResult<String> {
    let args: Vec<&str> = if staged.unwrap_or(false) {
        vec!["diff", "--no-color", "--staged"]
    } else {
        vec!["diff", "--no-color"]
    };
    let out = run_git(agent, &args)?;
    if !out.status.success() {
        return Err(HostError {
            msg: format!("git diff failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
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
    let n = limit.unwrap_or(20).to_string();
    let fmt = "%H%x1f%h%x1f%an%x1f%at%x1f%s";
    let out = run_git(agent, &["log", &format!("--pretty=format:{fmt}"), "-n", &n])?;
    if !out.status.success() {
        return Err(HostError {
            msg: format!("git log failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(parse_git_log_output(&String::from_utf8_lossy(&out.stdout)))
}

/// stage 文件；`paths` 为空时相当于 `git add --all`。
pub fn git_stage(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    let output = if paths.is_empty() {
        run_git(agent, &["add", "--all"])
    } else {
        let mut args: Vec<&str> = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git(agent, &args)
    }?;
    if !output.status.success() {
        return Err(HostError {
            msg: format!(
                "git add failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }
    Ok(())
}

/// unstage 文件；`paths` 为空时相当于全量 `git reset HEAD`。
pub fn git_unstage(agent: &MinimalAgent, paths: &[String]) -> HostResult<()> {
    let output = if paths.is_empty() {
        run_git(agent, &["reset", "HEAD"])
    } else {
        let mut args: Vec<&str> = vec!["reset", "HEAD", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git(agent, &args)
    }?;
    if !output.status.success() {
        return Err(HostError {
            msg: format!(
                "git reset failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }
    Ok(())
}

/// 执行 `git commit -m <message>`，返回短 hash。
pub fn git_commit(agent: &MinimalAgent, message: &str) -> HostResult<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "commit message is empty".into(),
        });
    }
    let output = run_git(agent, &["commit", "-m", trimmed])?;
    if !output.status.success() {
        return Err(HostError {
            msg: format!(
                "git commit failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let short = stdout
        .split('[')
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .and_then(|head| head.split_whitespace().nth(1))
        .unwrap_or("ok")
        .to_string();
    Ok(short)
}

/// 列出仓库本地分支。
pub fn git_branches(agent: &MinimalAgent) -> HostResult<Vec<BranchInfo>> {
    let repo = worktree_repo(agent)?;
    crate::domain::git_branch::branch_list(&repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

/// 切换当前检出的分支。
pub fn git_checkout(agent: &MinimalAgent, branch: &str) -> HostResult<()> {
    let repo = worktree_repo(agent)?;
    crate::domain::git_branch::branch_checkout(&repo, branch).map_err(|e| HostError {
        msg: format!("{e}"),
    })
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
    let limit = limit.unwrap_or(20).clamp(1, 50);
    let cwd = worktree_repo(agent)?;
    let mut cmd = StdCommand::new("gh");
    crate::win_process::apply_windows_no_window_std(&mut cmd);
    let output = cmd
        .current_dir(&cwd)
        .args([
            "pr",
            "list",
            "--limit",
            &limit.to_string(),
            "--json",
            "number,title,headRefName,author,updatedAt,url,isDraft",
        ])
        .output()
        .map_err(|e| HostError {
            msg: if e.kind() == std::io::ErrorKind::NotFound {
                "gh CLI not found — install GitHub CLI to list pull requests".into()
            } else {
                format!("spawn gh: {e}")
            },
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(HostError {
            msg: stderr.trim().to_string(),
        });
    }
    parse_gh_pr_json(&output.stdout)
}
