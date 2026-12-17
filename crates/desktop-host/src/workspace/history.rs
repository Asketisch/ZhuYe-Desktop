//! 工作区历史持久化、路径规范匹配与近期项目挑选原语（纯文件/路径逻辑，无全局状态）。

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};

/// 「最近项目」历史的最大保留条数。
pub const WORKSPACE_HISTORY_CAP: usize = 20;

/// 工作区历史条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub path: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub last_used: u64,
    #[serde(default)]
    pub session_count: usize,
    #[serde(default)]
    pub hidden: bool,
    /// 非 `None` 表示经 SSH 控制的远端工作区，值为 `remote-hosts.json` 中的主机名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_host: Option<String>,
}

/// 归一化 POSIX 远端路径（去重前导双斜杠与尾随 `/`，根目录保持 `"/"`，保留含真实空格的路径名）。
pub fn normalize_remote_path(raw: &str) -> String {
    let cleaned = raw.trim_matches(['\r', '\n', '\0']);
    if cleaned.trim().is_empty() {
        return String::new();
    }
    if cleaned.trim() == "/" {
        return "/".to_string();
    }
    let collapsed = if let Some(rest) = cleaned.strip_prefix("//") {
        format!("/{}", rest.trim_start_matches('/'))
    } else {
        cleaned.to_string()
    };
    let no_trail = collapsed.trim_end_matches('/');
    if no_trail.is_empty() && collapsed.starts_with('/') {
        "/".to_string()
    } else {
        no_trail.to_string()
    }
}

/// 判断历史条目是否与给定的 `(path, remote_host)` 匹配（本地与远端、不同远端主机严格隔离）。
pub fn same_workspace_entry(entry: &WorkspaceInfo, path: &str, remote_host: Option<&str>) -> bool {
    if entry.remote_host.as_deref() != remote_host {
        return false;
    }
    if remote_host.is_some() {
        normalize_remote_path(&entry.path) == normalize_remote_path(path)
    } else {
        same_path(Path::new(&entry.path), Path::new(path))
    }
}

/// 路径等价比对（同时兼容软链接或相对分量 `..`）。
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// 识别占位路径条目（`/`, `//`, `.`, `/.`, 空串）。
pub fn is_placeholder_workspace_path(path: &str) -> bool {
    let stripped = path.trim().trim_end_matches(['/', '\\']);
    stripped.is_empty() || stripped == "." || stripped.ends_with("/.") || stripped.ends_with("\\.")
}

/// 从 `workspaces.json` 原文挑选「最近使用的非隐藏、仍存在的本地目录」。
pub(crate) fn pick_last_used(raw: &str) -> Option<PathBuf> {
    let list: Vec<WorkspaceInfo> = serde_json::from_str(raw).ok()?;
    list.into_iter()
        .filter(|c| !c.hidden && c.remote_host.is_none())
        .filter(|c| PathBuf::from(&c.path).is_dir())
        .max_by_key(|c| c.last_used)
        .map(|c| PathBuf::from(c.path))
}

/// 读取 `workspaces.json`；文件不存在时返回空表，读取或解析失败时保留原文件并报错。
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

/// upsert 一条 workspace 记录并按最近使用降序裁剪后写回历史文件。
pub fn upsert_history(path: &Path, entry: WorkspaceInfo, unhide: bool) -> HostResult<()> {
    let mut list = read_history(path)?;
    let prev = list
        .iter()
        .find(|w| same_workspace_entry(w, &entry.path, entry.remote_host.as_deref()));
    let prev_count = prev.map_or(0, |w| w.session_count);
    let mut entry = entry;
    entry.session_count = prev_count;
    if !unhide && let Some(prev) = prev {
        entry.hidden = prev.hidden;
    }
    list.retain(|w| !same_workspace_entry(w, &entry.path, entry.remote_host.as_deref()));
    list.insert(0, entry);
    sort_and_cap(&mut list);
    write_history_file(path, &list)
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
            .any(|seen| same_path(Path::new(seen), target))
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
            if entry.remote_host.is_none() && same_path(Path::new(&entry.path), target) {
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
                remote_host: None,
            });
            changed += 1;
        }
    }

    if changed == 0 {
        return Ok(0);
    }

    sort_and_cap(&mut list);
    write_history_file(path, &list)?;
    Ok(changed)
}

/// 按规范化路径匹配把所有本地变体一并标记为 `hidden`。
pub fn hide_workspace_variants(list: &mut [WorkspaceInfo], path: &str) -> bool {
    let target = PathBuf::from(path);
    let mut matched = false;
    for entry in list.iter_mut() {
        if entry.remote_host.is_none() && same_path(Path::new(&entry.path), &target) {
            entry.hidden = true;
            matched = true;
        }
    }
    matched
}

/// 将指定本地或远端工作区在历史文件中标记为隐藏并清理占位路径。
pub(crate) fn hide_workspace_entry_in_file(
    file: &Path,
    path: String,
    remote_host: Option<String>,
) -> HostResult<()> {
    let mut list = read_history(file)?;
    let matched = if remote_host.is_some() {
        let mut hit = false;
        for entry in list.iter_mut() {
            if same_workspace_entry(entry, &path, remote_host.as_deref()) {
                entry.hidden = true;
                hit = true;
            }
        }
        hit
    } else {
        hide_workspace_variants(&mut list, &path)
    };
    if !matched {
        let stored_path = if remote_host.is_some() {
            normalize_remote_path(&path)
        } else {
            path
        };
        list.push(WorkspaceInfo {
            label: stored_path.clone(),
            path: stored_path,
            last_used: 0,
            session_count: 0,
            hidden: true,
            remote_host,
        });
    }
    list.retain(|entry| !is_placeholder_workspace_path(&entry.path));
    write_history_file(file, &list)
}

fn sort_and_cap(list: &mut Vec<WorkspaceInfo>) {
    list.sort_by_key(|a| std::cmp::Reverse(a.last_used));
    let mut visible = 0;
    list.retain(|entry| {
        if entry.hidden {
            return true;
        }
        visible += 1;
        visible <= WORKSPACE_HISTORY_CAP
    });
}

fn write_history_file(path: &Path, list: &[WorkspaceInfo]) -> HostResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(list).map_err(|e| HostError {
        msg: format!("serialize workspaces.json: {e}"),
    })?;
    crate::persistence::write_atomic(path, json.as_bytes())?;
    Ok(())
}

pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
