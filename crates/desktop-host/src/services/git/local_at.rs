//! 按显式本地仓库目录执行的无状态 Git 操作原语。
//!
//! 除常规本地服务委托外，P2P Tailscale 宿主机服务也复用本组函数，确保在不修改
//! 对端桌面端前台 `agent.workspace()` 的前提下，为远程节点提供多工作区并发访问。

use std::path::Path;
use std::process::Command as StdCommand;

use super::diff_stat::{
    MAX_GIT_DIFF_BYTES, git_working_tree_diff_at, populate_local_status_stats_at,
    truncate_git_diff_bytes,
};
use super::status::parse_status_z;
use super::{GhPullRequest, GitLogEntry, GitStatus, parse_gh_pr_json, parse_git_log_output};
use crate::domain::git_branch::BranchInfo;
use crate::domain::worktree::WorktreeInfo;
use crate::error::{HostError, HostResult};

fn same_worktree_path(a: &str, b: &Path) -> bool {
    let a_path = Path::new(a);
    match (std::fs::canonicalize(a_path), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a_path == b,
    }
}

pub(crate) fn run_git_at(cwd: &Path, args: &[&str]) -> HostResult<std::process::Output> {
    const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
    // stdout 留出略高于 MAX_GIT_DIFF_BYTES 的探测余量，用于准确触发截断尾标并避免分配数百 MB。
    const MAX_STDOUT_BYTES: usize = MAX_GIT_DIFF_BYTES + 1024;
    const MAX_STDERR_BYTES: usize = 256 * 1024;

    use std::io::Read;
    let mut cmd = StdCommand::new("git");
    crate::win_process::apply_windows_no_window_std(&mut cmd);
    let mut child = cmd
        .current_dir(cwd)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| HostError {
            msg: format!("spawn git: {e}"),
        })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let mut limited = r.by_ref().take(MAX_STDOUT_BYTES as u64);
            let _ = limited.read_to_end(&mut buf);
            // 排空剩余字节以防 git 因 SIGPIPE 误报非零状态码。
            let mut sink = [0u8; 8192];
            while let Ok(n) = r.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
        }
        buf
    });
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let mut limited = r.by_ref().take(MAX_STDERR_BYTES as u64);
            let _ = limited.read_to_end(&mut buf);
            let mut sink = [0u8; 4096];
            while let Ok(n) = r.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
        }
        buf
    });

    let deadline = std::time::Instant::now() + GIT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HostError {
                        msg: format!("git 命令超时（>{}s）", GIT_TIMEOUT.as_secs()),
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(HostError {
                    msg: format!("wait git: {e}"),
                });
            }
        }
    };
    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

/// 查询指定仓库目录的 `git status`。
pub fn git_status_at(repo: &Path) -> HostResult<GitStatus> {
    let paths_out = run_git_at(repo, &["status", "--porcelain=v1", "--branch", "-z"])?;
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
    populate_local_status_stats_at(repo, &mut entries);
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

fn is_not_git_repo_error(repo: &Path, stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    if text.contains("not a git repository") || text.contains("usage: git diff --no-index") {
        return true;
    }
    run_git_at(repo, &["rev-parse", "--is-inside-work-tree"])
        .map(|o| !o.status.success())
        .unwrap_or(false)
}

/// 读取指定仓库的 unified diff 文本（超过 4 MiB 时按 UTF-8 边界安全截断）。
pub fn git_diff_at(repo: &Path, staged: Option<bool>) -> HostResult<String> {
    let args: Vec<&str> = if staged.unwrap_or(false) {
        vec!["diff", "--no-color", "--staged"]
    } else {
        vec!["diff", "--no-color"]
    };
    let out = run_git_at(repo, &args)?;
    if !out.status.success() {
        if is_not_git_repo_error(repo, &out.stderr) {
            return Err(HostError {
                msg: "not a git repository".into(),
            });
        }
        return Err(HostError {
            msg: format!("git diff failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(truncate_git_diff_bytes(&out.stdout, MAX_GIT_DIFF_BYTES))
}

/// 读取指定仓库的完整工作区变更 diff（封装 `diff_stat::git_working_tree_diff_at`）。
pub fn git_full_working_tree_diff_at(repo: &Path) -> HostResult<String> {
    let status = git_status_at(repo)?;
    if !status.is_repo {
        return Ok(String::new());
    }
    git_working_tree_diff_at(repo, &status.entries)
}

/// 读取指定仓库最近 N 条 git 提交日志（上限 1..=200）。
pub fn git_log_at(repo: &Path, limit: Option<usize>) -> HostResult<Vec<GitLogEntry>> {
    let n = limit.unwrap_or(20).clamp(1, 200).to_string();
    let fmt = "%H%x1f%h%x1f%an%x1f%at%x1f%s";
    let out = run_git_at(repo, &["log", &format!("--pretty=format:{fmt}"), "-n", &n])?;
    if !out.status.success() {
        if is_not_git_repo_error(repo, &out.stderr) {
            return Err(HostError {
                msg: "not a git repository".into(),
            });
        }
        return Err(HostError {
            msg: format!("git log failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(parse_git_log_output(&String::from_utf8_lossy(&out.stdout)))
}

/// stage 指定仓库中的文件；`paths` 为空时等价于 `git add --all`。
pub fn git_stage_at(repo: &Path, paths: &[String]) -> HostResult<()> {
    let output = if paths.is_empty() {
        run_git_at(repo, &["add", "--all"])
    } else {
        let mut args: Vec<&str> = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git_at(repo, &args)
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

/// unstage 指定仓库中的文件；`paths` 为空时等价于全量 `git reset HEAD`。
pub fn git_unstage_at(repo: &Path, paths: &[String]) -> HostResult<()> {
    let output = if paths.is_empty() {
        run_git_at(repo, &["reset", "HEAD"])
    } else {
        let mut args: Vec<&str> = vec!["reset", "HEAD", "--"];
        args.extend(paths.iter().map(String::as_str));
        run_git_at(repo, &args)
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

/// 在指定仓库执行 `git commit -m <message>`，返回短 hash。
pub fn git_commit_at(repo: &Path, message: &str) -> HostResult<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "commit message is empty".into(),
        });
    }
    let output = run_git_at(repo, &["commit", "-m", trimmed])?;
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

/// 列出指定仓库本地分支。
pub fn git_branches_at(repo: &Path) -> HostResult<Vec<BranchInfo>> {
    crate::domain::git_branch::branch_list(repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

/// 切换指定仓库检出的分支。
pub fn git_checkout_at(repo: &Path, branch: &str) -> HostResult<()> {
    crate::domain::git_branch::branch_checkout(repo, branch).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

/// 列出指定仓库的 linked worktrees。
pub fn list_worktrees_at(repo: &Path) -> HostResult<Vec<WorktreeInfo>> {
    Ok(crate::domain::worktree::worktree_list(repo).unwrap_or_default())
}

/// 在指定仓库创建 linked worktree。
pub fn create_worktree_at(
    repo: &Path,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    let created = crate::domain::worktree::worktree_add(repo, name, branch, path.map(Path::new))
        .map_err(|e| HostError {
            msg: format!("{e}"),
        })?;
    let list = crate::domain::worktree::worktree_list(repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })?;
    list.into_iter()
        .find(|w| same_worktree_path(&w.path, &created))
        .ok_or_else(|| HostError {
            msg: format!("worktree 已创建但未出现在列表: {}", created.display()),
        })
}

/// 删除指定仓库中的 linked worktree。
pub fn remove_worktree_at(repo: &Path, path: &str, force: bool) -> HostResult<()> {
    crate::domain::worktree::worktree_remove(repo, Path::new(path), force).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

/// 清理指定仓库中失效的 worktree 行政登记。
pub fn prune_worktrees_at(repo: &Path) -> HostResult<()> {
    crate::domain::worktree::worktree_prune(repo).map_err(|e| HostError {
        msg: format!("{e}"),
    })
}

/// 在指定仓库调用 `gh pr list` 列出打开中的 GitHub PR。
pub fn gh_pr_list_at(repo: &Path, limit: Option<usize>) -> HostResult<Vec<GhPullRequest>> {
    let limit = limit.unwrap_or(20).clamp(1, 50);
    let mut cmd = StdCommand::new("gh");
    crate::win_process::apply_windows_no_window_std(&mut cmd);
    let output = cmd
        .current_dir(repo)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_repo_diff_and_log_return_concise_error() {
        let dir = tempfile::tempdir().unwrap();
        let diff_err = git_diff_at(dir.path(), Some(false)).unwrap_err();
        assert_eq!(diff_err.msg, "not a git repository");
        let log_err = git_log_at(dir.path(), Some(5)).unwrap_err();
        assert_eq!(log_err.msg, "not a git repository");
    }
}
