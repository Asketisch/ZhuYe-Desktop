//! 工作区管理与最近项目历史服务。

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 「最近项目」历史的最大保留条数。
pub const WORKSPACE_HISTORY_CAP: usize = 20;
static HISTORY_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// 工作区历史条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub path: String,
    pub label: String,
    pub last_used: u64,
    pub session_count: usize,
    #[serde(default)]
    pub hidden: bool,
}

/// 多目录综合工作区状态（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDirsInfo {
    /// 主工作区（规范根：memory / skills / rollout 相对它）。
    pub main: String,
    /// 附加目录（拼进 sandbox_writable，文件工具边界放行）。
    pub additional: Vec<String>,
}

fn workspaces_file() -> Option<PathBuf> {
    zhuye_config::paths::data_path(&["workspaces.json"])
}

/// 不存在时返回空表；读取或解析失败时保留原文件并报告错误。
pub fn read_history(path: &Path) -> HostResult<Vec<WorkspaceInfo>> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    serde_json::from_str(&raw).map_err(|error| HostError {
        msg: format!("read {}: {error}", path.display()),
    })
}

/// upsert 一条 workspace 记录并写回历史文件。
pub fn upsert_history(path: &Path, entry: WorkspaceInfo, unhide: bool) -> HostResult<()> {
    let mut list = read_history(path)?;
    let prev = list.iter().find(|w| w.path == entry.path);
    let prev_count = prev.map_or(0, |w| w.session_count);
    let mut entry = entry;
    entry.session_count = prev_count;
    if !unhide && let Some(prev) = prev {
        entry.hidden = prev.hidden;
    }
    list.retain(|w| w.path != entry.path);
    list.insert(0, entry);
    list.sort_by_key(|a| std::cmp::Reverse(a.last_used));
    let mut visible = 0;
    list.retain(|entry| {
        if entry.hidden {
            return true;
        }
        visible += 1;
        visible <= WORKSPACE_HISTORY_CAP
    });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(&list).map_err(|e| HostError {
        msg: format!("serialize workspaces.json: {e}"),
    })?;
    crate::persistence::write_atomic(path, json.as_bytes())?;
    Ok(())
}

/// 批量登记外部导入会话关联的工作区目录到 `workspaces.json`（取消既有隐藏标记，不覆盖当前活跃工作区的最近使用顺位）。
pub fn register_imported_workspaces_in(path: &Path, workspaces: &[String]) -> HostResult<usize> {
    let mut candidates: Vec<String> = Vec::new();
    for raw in workspaces {
        let trimmed = raw.trim();
        if trimmed.is_empty() || is_placeholder_workspace_path(trimmed) {
            continue;
        }
        let target = Path::new(trimmed);
        if candidates
            .iter()
            .any(|seen| crate::workspace_state::same_path(Path::new(seen), target))
        {
            continue;
        }
        candidates.push(trimmed.to_string());
    }
    if candidates.is_empty() {
        return Ok(0);
    }

    let mut list = read_history(path)?;
    list.retain(|entry| !is_placeholder_workspace_path(&entry.path));
    // 新增或恢复隐藏项时避免抢占用户当前最近使用工作区的置顶顺位（无可见工作区时再取当前时间）。
    let import_ts = list
        .iter()
        .filter(|e| !e.hidden && e.last_used > 0)
        .map(|e| e.last_used)
        .max()
        .map_or_else(unix_now, |max_ts| max_ts.saturating_sub(1).max(1));

    let mut changed = 0usize;
    for ws in &candidates {
        let target = Path::new(ws);
        let mut matched_any = false;
        for entry in list.iter_mut() {
            if crate::workspace_state::same_path(Path::new(&entry.path), target) {
                matched_any = true;
                if entry.hidden {
                    entry.hidden = false;
                    entry.last_used = import_ts;
                    changed += 1;
                } else if entry.last_used == 0 {
                    entry.last_used = import_ts;
                    changed += 1;
                }
            }
        }
        if !matched_any && target.is_dir() {
            let label = target
                .file_name()
                .map_or_else(|| ws.clone(), |n| n.to_string_lossy().into_owned());
            list.push(WorkspaceInfo {
                path: ws.clone(),
                label,
                last_used: import_ts,
                session_count: 0,
                hidden: false,
            });
            changed += 1;
        }
    }

    if changed == 0 {
        return Ok(0);
    }

    list.sort_by_key(|a| std::cmp::Reverse(a.last_used));
    let mut visible = 0;
    list.retain(|entry| {
        if entry.hidden {
            return true;
        }
        visible += 1;
        visible <= WORKSPACE_HISTORY_CAP
    });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(&list).map_err(|e| HostError {
        msg: format!("serialize workspaces.json: {e}"),
    })?;
    crate::persistence::write_atomic(path, json.as_bytes())?;
    Ok(changed)
}

/// 将导入会话关联的工作区目录批量登记到当前 `$ZHUYE_HOME/workspaces.json`。
pub fn register_imported_workspaces(workspaces: &[String]) -> HostResult<usize> {
    let _guard = HISTORY_LOCK.lock();
    let Some(file) = workspaces_file() else {
        return Ok(0);
    };
    register_imported_workspaces_in(&file, workspaces)
}

/// 列出已知 workspace（从 `~/.zhuye/workspaces.json` 读取）。
pub fn list_workspaces() -> HostResult<Vec<WorkspaceInfo>> {
    let _guard = HISTORY_LOCK.lock();
    let path = workspaces_file().ok_or_else(|| HostError {
        msg: "no HOME dir".into(),
    })?;
    let list = read_history(&path)?;
    if list.is_empty() {
        let cur =
            dirs::home_dir().map_or_else(|| ".".to_string(), |h| h.join(".").display().to_string());
        return Ok(vec![WorkspaceInfo {
            path: cur,
            label: "default".to_string(),
            last_used: 0,
            session_count: 0,
            hidden: false,
        }]);
    }
    Ok(list)
}

/// 切换主工作区并持久化「最近项目」历史。
pub async fn set_workspace(
    agent: &MinimalAgent,
    path: String,
    unhide: Option<bool>,
) -> HostResult<()> {
    let _transition = agent.inner.session_transition_lock.lock().await;
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(HostError {
            msg: format!("workspace path does not exist: {path}"),
        });
    }
    if !p.is_dir() {
        return Err(HostError {
            msg: format!("workspace path is not a directory: {path}"),
        });
    }
    if let Some(hist) = workspaces_file() {
        let _guard = HISTORY_LOCK.lock();
        let label = p
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        let entry = WorkspaceInfo {
            path: path.clone(),
            label,
            last_used: unix_now(),
            session_count: 0,
            hidden: false,
        };
        if let Err(e) = upsert_history(&hist, entry, unhide.unwrap_or(false)) {
            tracing::warn!("[zhuye-gui] persist workspace history failed: {}", e.msg);
        }
    }
    agent.set_workspace(p);
    Ok(())
}

/// 识别占位路径条目（`/`, `//`, `.`, `/.`, 空串）。
pub fn is_placeholder_workspace_path(path: &str) -> bool {
    let stripped = path.trim().trim_end_matches(['/', '\\']);
    stripped.is_empty() || stripped == "." || stripped.ends_with("/.") || stripped.ends_with("\\.")
}

/// 按规范化路径匹配把所有变体一并标记为 `hidden`。
pub fn hide_workspace_variants(list: &mut [WorkspaceInfo], path: &str) -> bool {
    let target = PathBuf::from(path);
    let mut matched = false;
    for entry in list.iter_mut() {
        if crate::workspace_state::same_path(Path::new(&entry.path), &target) {
            entry.hidden = true;
            matched = true;
        }
    }
    matched
}

/// 从最近项目列表隐藏指定目录（保留磁盘文件与历史会话）。
pub fn remove_workspace(path: String) -> HostResult<()> {
    let _guard = HISTORY_LOCK.lock();
    let file = workspaces_file().ok_or_else(|| HostError {
        msg: "no HOME dir".into(),
    })?;
    let mut list = read_history(&file)?;
    if !hide_workspace_variants(&mut list, &path) {
        list.push(WorkspaceInfo {
            label: path.clone(),
            path,
            last_used: 0,
            session_count: 0,
            hidden: true,
        });
    }
    list.retain(|entry| !is_placeholder_workspace_path(&entry.path));
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(&list).map_err(|e| HostError { msg: e.to_string() })?;
    crate::persistence::write_atomic(&file, &json)?;
    Ok(())
}

/// 读取当前主工作区路径。
pub fn current_workspace(agent: &MinimalAgent) -> String {
    agent.workspace().display().to_string()
}

/// 清除当前项目工作区绑定，进入「不属于任何工作区」的无归属会话模式。
pub async fn clear_workspace(agent: &MinimalAgent) -> HostResult<()> {
    let _transition = agent.inner.session_transition_lock.lock().await;
    crate::workspace_state::WorkspaceState::set_unassigned();
    Ok(())
}

/// 设置主工作区与附加目录集（全量覆盖）。
pub async fn set_workspace_dirs(
    agent: &MinimalAgent,
    main: String,
    additional: Vec<String>,
) -> HostResult<()> {
    let _transition = agent.inner.session_transition_lock.lock().await;
    let main_path = PathBuf::from(&main);
    if !main_path.exists() {
        return Err(HostError {
            msg: format!("workspace path does not exist: {main}"),
        });
    }
    if !main_path.is_dir() {
        return Err(HostError {
            msg: format!("workspace path is not a directory: {main}"),
        });
    }
    let mut extra: Vec<PathBuf> = Vec::new();
    for dir in &additional {
        let p = PathBuf::from(dir);
        if !p.exists() {
            return Err(HostError {
                msg: format!("additional dir does not exist: {dir}"),
            });
        }
        if !p.is_dir() {
            return Err(HostError {
                msg: format!("additional path is not a directory: {dir}"),
            });
        }
        if crate::workspace_state::same_path(&p, &main_path) {
            continue;
        }
        if extra
            .iter()
            .any(|x| crate::workspace_state::same_path(x, &p))
        {
            continue;
        }
        extra.push(p);
    }
    agent.set_workspace(main_path);
    crate::workspace_state::WorkspaceState::set_additional_dirs(extra);
    Ok(())
}

/// 读取当前多目录综合工作区状态（主 + 附加）。
pub fn current_workspace_dirs(agent: &MinimalAgent) -> WorkspaceDirsInfo {
    WorkspaceDirsInfo {
        main: agent.workspace().display().to_string(),
        additional: crate::workspace_state::WorkspaceState::additional_dirs()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect(),
    }
}

/// 在系统文件管理器中定位并选中 `path`。
pub fn reveal_path(path: &str) -> HostResult<()> {
    let p = PathBuf::from(path);
    if !p.exists() {
        return Err(HostError {
            msg: format!("path does not exist: {path}"),
        });
    }

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(&p);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(format!("/select,{}", p.display()));
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let target = if p.is_dir() {
            p.clone()
        } else {
            parent_or_err(&p)?
        };
        let mut c = std::process::Command::new("xdg-open");
        c.arg(&target);
        c
    };

    let status = cmd.status().map_err(|e| HostError {
        msg: format!("failed to launch file manager: {e}"),
    })?;
    if !status.success() {
        return Err(HostError {
            msg: format!("file manager exited with {status}"),
        });
    }
    Ok(())
}

/// Linux fallback：文件路径取父目录（无父目录视为错误）。
#[cfg(all(unix, not(target_os = "macos")))]
fn parent_or_err(p: &Path) -> HostResult<PathBuf> {
    p.parent()
        .map(Path::to_path_buf)
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| HostError {
            msg: format!("no parent directory for {}", p.display()),
        })
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests;
