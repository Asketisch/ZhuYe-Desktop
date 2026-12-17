//! SSH 远程工作区 Git / Worktree / PR 代理实现（命令经 `remote_ext::ssh_exec_raw` 转发至 Sidecar）。

use std::time::Duration;

use crate::domain::git_branch::{BranchInfo, parse_branch_list_raw, validate_branch_name};
use crate::domain::worktree::{WorktreeInfo, parse_worktree_porcelain_raw, validate_worktree_name};
use crate::error::{HostError, HostResult};
use crate::remote_ext::{sh_quote, ssh_exec_raw, validate_remote_rel_path};
use crate::services::git::diff_stat::{merge_numstats, parse_numstat_z, populate_entry_stats};
use crate::services::git::{
    GhPullRequest, GitLogEntry, GitStatus, parse_gh_pr_json, parse_git_log_output, parse_status_z,
};
use crate::state::MinimalAgent;

const REMOTE_GIT_TIMEOUT: Duration = Duration::from_secs(20);

struct CmdOut {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    code: Option<i32>,
    success: bool,
}

async fn run_ssh_script(
    agent: &MinimalAgent,
    host_name: &str,
    script: &str,
    stdin_bytes: Option<&[u8]>,
) -> HostResult<CmdOut> {
    let (code, success, stdout, stderr) =
        ssh_exec_raw(agent, host_name, script, stdin_bytes, REMOTE_GIT_TIMEOUT).await?;
    Ok(CmdOut {
        stdout,
        stderr,
        code,
        success,
    })
}

async fn run_remote_git(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    git_cmd: &str,
    stdin_bytes: Option<&[u8]>,
) -> HostResult<CmdOut> {
    let clean = cwd.trim_matches(['\r', '\n', '\0']);
    if clean.trim().is_empty() {
        return Err(HostError {
            msg: "远程会话工作目录为空".into(),
        });
    }
    let script = format!(
        "cd -P -- {} || {{ echo 'remote dir missing' >&2; exit 42; }}\n\
         GIT_LITERAL_PATHSPECS=1 {git_cmd}",
        sh_quote(clean)
    );
    run_ssh_script(agent, host_name, &script, stdin_bytes).await
}

pub(crate) async fn remote_git_status(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<GitStatus> {
    let out = run_remote_git(
        agent,
        host_name,
        cwd,
        "git -c core.quotepath=off status --porcelain=v1 --branch -z",
        None,
    )
    .await?;
    if !out.success {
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
    let (branch, upstream, ahead, behind, mut entries) = parse_status_z(&out.stdout);
    if entries.iter().any(|e| e.status != "??") {
        let need_staged = entries.iter().any(|e| e.staged);
        let (unstaged, staged) = tokio::join!(
            run_remote_git(
                agent,
                host_name,
                cwd,
                "git -c core.quotepath=off diff --numstat -z",
                None
            ),
            async {
                if need_staged {
                    Some(
                        run_remote_git(
                            agent,
                            host_name,
                            cwd,
                            "git -c core.quotepath=off diff --numstat --cached -z",
                            None,
                        )
                        .await,
                    )
                } else {
                    None
                }
            }
        );
        let mut stats = std::collections::HashMap::new();
        if let Ok(u) = unstaged
            && u.success
        {
            stats = merge_numstats(stats, parse_numstat_z(&u.stdout));
        }
        if let Some(Ok(s)) = staged
            && s.success
        {
            stats = merge_numstats(stats, parse_numstat_z(&s.stdout));
        }
        populate_entry_stats(&mut entries, &stats, None);
    }
    let raw = String::from_utf8_lossy(&out.stdout).replace('\0', "\n");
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

pub(crate) async fn remote_git_working_tree_diff(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<String> {
    let cmd = "git -c core.quotepath=off diff --no-color HEAD 2>/dev/null || { git -c core.quotepath=off diff --no-color --cached; git -c core.quotepath=off diff --no-color; }";
    let out = run_remote_git(agent, host_name, cwd, cmd, None).await?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub(crate) async fn remote_git_diff(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    staged: Option<bool>,
) -> HostResult<String> {
    let cmd = if staged.unwrap_or(false) {
        "git -c core.quotepath=off diff --no-color --staged"
    } else {
        "git -c core.quotepath=off diff --no-color"
    };
    let out = run_remote_git(agent, host_name, cwd, cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git diff failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub(crate) async fn remote_git_log(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GitLogEntry>> {
    let n = limit.unwrap_or(20).clamp(1, 200);
    let cmd = format!(
        "git -c core.quotepath=off log '--pretty=format:%H%x1f%h%x1f%an%x1f%at%x1f%s' -n {n}"
    );
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git log failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(parse_git_log_output(&String::from_utf8_lossy(&out.stdout)))
}

fn quote_path_args(paths: &[String]) -> HostResult<String> {
    let mut parts = Vec::with_capacity(paths.len());
    for p in paths {
        validate_remote_rel_path(p).map_err(|msg| HostError { msg })?;
        if p.starts_with('-') {
            return Err(HostError {
                msg: format!("非法路径参数: {p}"),
            });
        }
        parts.push(sh_quote(p));
    }
    Ok(parts.join(" "))
}

pub(crate) async fn remote_git_stage(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    paths: &[String],
) -> HostResult<()> {
    let cmd = if paths.is_empty() {
        "git -c core.quotepath=off add --all".to_string()
    } else {
        format!(
            "git -c core.quotepath=off add -- {}",
            quote_path_args(paths)?
        )
    };
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git add failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(())
}

pub(crate) async fn remote_git_unstage(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    paths: &[String],
) -> HostResult<()> {
    let cmd = if paths.is_empty() {
        "git -c core.quotepath=off reset HEAD".to_string()
    } else {
        format!(
            "git -c core.quotepath=off reset HEAD -- {}",
            quote_path_args(paths)?
        )
    };
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git reset failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(())
}

pub(crate) async fn remote_git_commit(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    message: &str,
) -> HostResult<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "commit message is empty".into(),
        });
    }
    let out = run_remote_git(
        agent,
        host_name,
        cwd,
        "git -c core.quotepath=off commit -F -",
        Some(trimmed.as_bytes()),
    )
    .await?;
    if !out.success {
        return Err(HostError {
            msg: format!(
                "git commit failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(stdout
        .split('[')
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .and_then(|head| head.split_whitespace().nth(1))
        .unwrap_or("ok")
        .to_string())
}

pub(crate) async fn remote_git_branches(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<Vec<BranchInfo>> {
    let out = run_remote_git(
        agent,
        host_name,
        cwd,
        "git -c core.quotepath=off for-each-ref refs/heads '--format=%(refname:short)%00%(HEAD)'",
        None,
    )
    .await?;
    if !out.success {
        return Err(HostError {
            msg: format!(
                "git branch failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ),
        });
    }
    Ok(parse_branch_list_raw(&String::from_utf8_lossy(&out.stdout)))
}

pub(crate) async fn remote_git_checkout(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    branch: &str,
) -> HostResult<()> {
    validate_branch_name(branch).map_err(|e| HostError { msg: e.to_string() })?;
    let cmd = format!(
        "git -c core.quotepath=off checkout -q -- {}",
        sh_quote(branch)
    );
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!(
                "git checkout failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ),
        });
    }
    Ok(())
}

pub(crate) async fn remote_list_worktrees(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<Vec<WorktreeInfo>> {
    let out = run_remote_git(
        agent,
        host_name,
        cwd,
        "git -c core.quotepath=off worktree list --porcelain",
        None,
    )
    .await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let mut list = parse_worktree_porcelain_raw(&String::from_utf8_lossy(&out.stdout), false);
    if list.len() > 1 {
        let mut dirs = Vec::new();
        for w in &list {
            dirs.push(sh_quote(&w.path));
        }
        let dirty_script = format!(
            "for p in {}; do\n\
               d=0; [ -d \"$p\" ] && [ -n \"$(git -C \"$p\" status --porcelain 2>/dev/null)\" ] && d=1;\n\
               printf '%s\\t%s\\n' \"$d\" \"$p\";\n\
             done",
            dirs.join(" ")
        );
        if let Ok(dirty_out) = run_ssh_script(agent, host_name, &dirty_script, None).await
            && dirty_out.success
        {
            for line in String::from_utf8_lossy(&dirty_out.stdout).lines() {
                if let Some((flag, path)) = line.split_once('\t')
                    && let Some(item) = list.iter_mut().find(|w| w.path == path)
                {
                    item.dirty = flag.trim() == "1";
                    item.stranded = item.isolated && item.dirty;
                }
            }
        }
    }
    Ok(list)
}

pub(crate) async fn remote_create_worktree(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    name: &str,
    branch: Option<&str>,
    path: Option<&str>,
) -> HostResult<WorktreeInfo> {
    validate_worktree_name(name).map_err(|e| HostError { msg: e.to_string() })?;
    let branch_name = branch
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    validate_branch_name(branch_name).map_err(|e| HostError { msg: e.to_string() })?;

    let target_expr = if let Some(p) = path.map(str::trim).filter(|s| !s.is_empty()) {
        validate_remote_rel_path(p).map_err(|msg| HostError { msg })?;
        sh_quote(p)
    } else {
        format!("\"$(dirname \"$root\")/$(basename \"$root\")-worktrees/{name}\"")
    };
    let script = format!(
        "root=$(cd -P -- {} && pwd -P) || exit 42\n\
         cd -- \"$root\" || exit 42\n\
         wt_path={target_expr}\n\
         mkdir -p -- \"$(dirname -- \"$wt_path\")\"\n\
         git -c core.quotepath=off worktree add -b {} \"$wt_path\" HEAD 2>/dev/null || git -c core.quotepath=off worktree add \"$wt_path\" {}",
        sh_quote(cwd),
        sh_quote(branch_name),
        sh_quote(branch_name)
    );
    let out = run_ssh_script(agent, host_name, &script, None).await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let all = remote_list_worktrees(agent, host_name, cwd).await?;
    all.into_iter()
        .find(|w| w.branch == branch_name || w.path.ends_with(&format!("/{name}")))
        .ok_or_else(|| HostError {
            msg: "远端 worktree 已创建但未出现在列表中".into(),
        })
}

pub(crate) async fn remote_remove_worktree(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    path: &str,
    force: bool,
) -> HostResult<()> {
    let flag = if force { "--force " } else { "" };
    let cmd = format!("git worktree remove {flag}-- {}", sh_quote(path.trim()));
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(())
}

pub(crate) async fn remote_prune_worktrees(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
) -> HostResult<()> {
    let out = run_remote_git(agent, host_name, cwd, "git worktree prune", None).await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(())
}

pub(crate) async fn remote_gh_pr_list(
    agent: &MinimalAgent,
    host_name: &str,
    cwd: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GhPullRequest>> {
    let n = limit.unwrap_or(20).clamp(1, 50);
    let cmd = format!(
        "gh pr list --limit {n} --json number,title,headRefName,author,updatedAt,url,isDraft"
    );
    let out = run_remote_git(agent, host_name, cwd, &cmd, None).await?;
    if !out.success {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(HostError {
            msg: if out.code == Some(127) {
                "远端主机未安装 gh CLI，无法列出 Pull Requests".into()
            } else {
                stderr.trim().to_string()
            },
        });
    }
    parse_gh_pr_json(&out.stdout)
}
