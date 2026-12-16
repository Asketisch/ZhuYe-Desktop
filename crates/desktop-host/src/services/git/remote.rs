//! SSH 远程工作区 Git / Worktree / PR 代理实现（复用本地解析器保证与 UI 契约完全同构）。

use std::time::Duration;

use crate::domain::git_branch::{BranchInfo, parse_branch_list_raw, validate_branch_name};
use crate::domain::worktree::{WorktreeInfo, parse_worktree_porcelain_raw, validate_worktree_name};
use crate::error::{HostError, HostResult};
use crate::services::git::diff_stat::{merge_numstats, parse_numstat_z, populate_entry_stats};
use crate::services::git::{
    GhPullRequest, GitLogEntry, GitStatus, parse_gh_pr_json, parse_git_log_output, parse_status_z,
};
use crate::state::remote::RemoteHost;
use crate::state::remote::transport::sh_quote;
use crate::state::remote::workspace_proxy::{
    RemoteCmdOutput, run_remote_ws_cmd, validate_remote_rel_path,
};

const REMOTE_GIT_TIMEOUT: Duration = Duration::from_secs(20);

async fn run_remote_git(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    git_cmd: &str,
    stdin_bytes: Option<&[u8]>,
) -> HostResult<RemoteCmdOutput> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "远程会话工作目录为空".into(),
        });
    }
    let script = format!(
        "cd -P -- {} || {{ echo 'remote dir missing' >&2; exit 42; }}\n\
         GIT_LITERAL_PATHSPECS=1 {git_cmd}",
        sh_quote(trimmed)
    );
    run_remote_ws_cmd(host, password, &script, stdin_bytes, REMOTE_GIT_TIMEOUT)
        .await
        .map_err(HostError::from)
}

pub(crate) async fn remote_git_status(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
) -> HostResult<GitStatus> {
    let out = run_remote_git(
        host,
        password,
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
                host,
                password,
                cwd,
                "git -c core.quotepath=off diff --numstat -z",
                None
            ),
            async {
                if need_staged {
                    Some(
                        run_remote_git(
                            host,
                            password,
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
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
) -> HostResult<String> {
    let cmd = "git -c core.quotepath=off diff --no-color HEAD 2>/dev/null || { git -c core.quotepath=off diff --no-color --cached; git -c core.quotepath=off diff --no-color; }";
    let out = run_remote_git(host, password, cwd, cmd, None).await?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub(crate) async fn remote_git_diff(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    staged: Option<bool>,
) -> HostResult<String> {
    let cmd = if staged.unwrap_or(false) {
        "git -c core.quotepath=off diff --no-color --staged"
    } else {
        "git -c core.quotepath=off diff --no-color"
    };
    let out = run_remote_git(host, password, cwd, cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git diff failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

pub(crate) async fn remote_git_log(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GitLogEntry>> {
    let n = limit.unwrap_or(20).clamp(1, 200);
    let cmd = format!(
        "git -c core.quotepath=off log '--pretty=format:%H%x1f%h%x1f%an%x1f%at%x1f%s' -n {n}"
    );
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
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
    host: &RemoteHost,
    password: Option<&str>,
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
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git add failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(())
}

pub(crate) async fn remote_git_unstage(
    host: &RemoteHost,
    password: Option<&str>,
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
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: format!("git reset failed: {}", String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(())
}

pub(crate) async fn remote_git_commit(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    message: &str,
) -> HostResult<String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "commit message is empty".into(),
        });
    }
    // 经 stdin (`-F -`) 传递提交信息，消除远端 shell 引号注入。
    let out = run_remote_git(
        host,
        password,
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
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
) -> HostResult<Vec<BranchInfo>> {
    let out = run_remote_git(
        host,
        password,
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
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    branch: &str,
) -> HostResult<()> {
    validate_branch_name(branch).map_err(|e| HostError {
        msg: format!("{e}"),
    })?;
    let cmd = format!(
        "git -c core.quotepath=off checkout -q -- {}",
        sh_quote(branch)
    );
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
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
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
) -> HostResult<Vec<WorktreeInfo>> {
    let out = run_remote_git(
        host,
        password,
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
    // 并行/轻量检查各隔离 worktree 是否存在未提交改动以标注 stranded。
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
        if let Ok(dirty_out) =
            run_remote_ws_cmd(host, password, &dirty_script, None, REMOTE_GIT_TIMEOUT).await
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
    host: &RemoteHost,
    password: Option<&str>,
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
        format!(
            "\"$(dirname \"$root\")/$(basename \"$root\")-worktrees/{}\"",
            name
        )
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
    let out = run_remote_ws_cmd(host, password, &script, None, REMOTE_GIT_TIMEOUT)
        .await
        .map_err(HostError::from)?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let all = remote_list_worktrees(host, password, cwd).await?;
    all.into_iter()
        .find(|w| w.branch == branch_name || w.path.ends_with(&format!("/{name}")))
        .ok_or_else(|| HostError {
            msg: "远端 worktree 已创建但未出现在列表中".into(),
        })
}

pub(crate) async fn remote_remove_worktree(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    path: &str,
    force: bool,
) -> HostResult<()> {
    let flag = if force { "--force " } else { "" };
    let cmd = format!("git worktree remove {flag}-- {}", sh_quote(path.trim()));
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(())
}

pub(crate) async fn remote_prune_worktrees(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
) -> HostResult<()> {
    let out = run_remote_git(host, password, cwd, "git worktree prune", None).await?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(())
}

pub(crate) async fn remote_gh_pr_list(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    limit: Option<usize>,
) -> HostResult<Vec<GhPullRequest>> {
    let n = limit.unwrap_or(20).clamp(1, 50);
    let cmd = format!(
        "gh pr list --limit {n} --json number,title,headRefName,author,updatedAt,url,isDraft"
    );
    let out = run_remote_git(host, password, cwd, &cmd, None).await?;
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
