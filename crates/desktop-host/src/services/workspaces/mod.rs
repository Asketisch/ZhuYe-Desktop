//! 工作区管理与最近项目历史服务（经 `MinimalAgent::host_workspace` 按实例隔离执行）。

// Linux 腿 `reveal_path` 的 `parent_or_err` 只在 `all(unix, not(macos))` 下编译,
// 导入保持同 cfg,避免其余平台出现未使用导入告警。
#[cfg(all(unix, not(target_os = "macos")))]
use std::path::Path;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

pub use crate::workspace::history::{
    WORKSPACE_HISTORY_CAP, WorkspaceInfo, hide_workspace_variants, is_placeholder_workspace_path,
    normalize_remote_path, read_history, register_imported_workspaces_in, same_path,
    upsert_history,
};

/// 多目录综合工作区状态（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDirsInfo {
    /// 主工作区（规范根：memory / skills / rollout 相对它）。
    pub main: String,
    /// 附加目录（拼进 sandbox_writable，文件工具边界放行）。
    pub additional: Vec<String>,
}

/// 将导入会话关联的工作区目录批量登记到该宿主实例的 `workspaces.json`。
pub fn register_imported_workspaces(
    agent: &MinimalAgent,
    workspaces: &[String],
) -> HostResult<usize> {
    agent
        .inner
        .host_workspace
        .register_imported_workspaces(workspaces)
}

/// 无显式 `MinimalAgent` 时按 `$ZHUYE_HOME/workspaces.json` 登记导入工作区。
pub(crate) fn register_imported_workspaces_default(workspaces: &[String]) -> HostResult<usize> {
    let Some(file) = zhuye_config::paths::data_path(&["workspaces.json"]) else {
        return Ok(0);
    };
    register_imported_workspaces_in(&file, workspaces)
}

/// 列出当前宿主实例可见的 workspace 历史条目。
pub fn list_workspaces(agent: &MinimalAgent) -> HostResult<Vec<WorkspaceInfo>> {
    agent.inner.host_workspace.list_history()
}

/// 切换主工作区并持久化「最近项目」历史。
pub async fn set_workspace(
    agent: &MinimalAgent,
    path: String,
    unhide: Option<bool>,
) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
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
    let prev_ws = agent.workspace();
    let was_unassigned = agent.is_unassigned_workspace();
    let had_remote = agent.is_foreground_remote();
    let had_bound = agent.bound_session_id().is_some();
    let ws_changed = was_unassigned || !same_path(&prev_ws, &p);
    agent
        .inner
        .host_workspace
        .record_workspace_used(&p, unhide.unwrap_or(false));
    agent.set_workspace(p);
    if ws_changed || had_remote || had_bound {
        agent.sessions().set_foreground_remote(None);
        agent
            .sessions()
            .unbind_foreground(agent, ws_changed || had_remote)
            .map_err(|e| HostError {
                msg: format!("unbind_foreground failed: {e:#}"),
            })?;
    }
    Ok(())
}

/// 切换至经 SSH 控制的远端工作区（不校验本机磁盘路径，持久化历史并无损解绑旧会话进入新会话准备态）。
pub async fn set_remote_workspace(
    agent: &MinimalAgent,
    remote_host: String,
    path: String,
    unhide: Option<bool>,
) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
    let host_trimmed = remote_host.trim().to_string();
    let norm_path = normalize_remote_path(&path);
    if host_trimmed.is_empty() || is_placeholder_workspace_path(&norm_path) {
        return Err(HostError {
            msg: format!("invalid remote workspace: {remote_host}:{path}"),
        });
    }
    if !crate::remote_ext::is_remote_extension_ready(agent) {
        return Err(HostError {
            msg: "扩展「Remote Connect」未安装或未启用，请先在扩展中心安装启用".into(),
        });
    }
    let is_ts = crate::state::parse_tailscale_peer_key(&host_trimmed).is_some();
    if is_ts {
        if crate::services::connect::resolve_tailscale_endpoint(agent, &host_trimmed)
            .await
            .is_none()
        {
            return Err(HostError {
                msg: format!("Tailscale 节点端点未注册或不可达: {host_trimmed}"),
            });
        }
    } else if !crate::services::connect::list_remote_hosts(agent)
        .await?
        .iter()
        .any(|h| h.name == host_trimmed)
    {
        return Err(HostError {
            msg: format!("远程主机不存在: {host_trimmed}"),
        });
    }
    agent.inner.host_workspace.record_remote_workspace_used(
        &host_trimmed,
        &norm_path,
        unhide.unwrap_or(false),
    );
    let had_bound = agent.bound_session_id().is_some();
    agent
        .sessions()
        .set_foreground_remote_target_ws(Some((host_trimmed, norm_path)));
    agent.sessions().detach_foreground_remote_session();
    if had_bound {
        agent
            .sessions()
            .unbind_foreground(agent, false)
            .map_err(|e| HostError {
                msg: format!("unbind_foreground failed: {e:#}"),
            })?;
    }
    Ok(())
}

/// 登记对端 Tailscale P2P 端点并切换为当前激活远程工作区（零 SSH 密钥交互）。
pub async fn set_tailscale_workspace(
    agent: &MinimalAgent,
    endpoint: crate::state::TailscalePeerEndpoint,
    path: String,
    unhide: Option<bool>,
) -> HostResult<()> {
    let key = match crate::remote_ext::call_sidecar(
        agent,
        zhuye_remote_ipc::SidecarRequest::RegisterPeerEndpoint { endpoint },
    )
    .await?
    {
        zhuye_remote_ipc::SidecarResponse::String(k) => k,
        _ => {
            return Err(HostError {
                msg: "Sidecar 返回非预期 RegisterPeerEndpoint 响应".into(),
            });
        }
    };
    set_remote_workspace(agent, key, path, unhide).await
}

/// 从最近项目列表隐藏指定目录（保留磁盘文件与历史会话）。
pub fn remove_workspace(agent: &MinimalAgent, path: String) -> HostResult<()> {
    remove_workspace_entry(agent, path, None)
}

/// 按 `(path, remote_host)` 从最近项目列表隐藏本地或 SSH 远端工作区。
pub fn remove_workspace_entry(
    agent: &MinimalAgent,
    path: String,
    remote_host: Option<String>,
) -> HostResult<()> {
    agent
        .inner
        .host_workspace
        .hide_workspace_entry(path, remote_host)
}

/// 读取当前主工作区路径。
pub fn current_workspace(agent: &MinimalAgent) -> String {
    agent.workspace().display().to_string()
}

/// 清除当前项目工作区绑定，进入「不属于任何工作区」的无归属会话模式。
pub async fn clear_workspace(agent: &MinimalAgent) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
    let had_bound = agent.bound_session_id().is_some();
    let had_remote = agent.is_foreground_remote();
    let was_assigned = !agent.is_unassigned_workspace();
    agent.set_unassigned_workspace();
    if had_bound || had_remote || was_assigned {
        agent.sessions().set_foreground_remote(None);
        agent
            .sessions()
            .unbind_foreground(agent, was_assigned || had_remote)
            .map_err(|e| HostError {
                msg: format!("unbind_foreground failed: {e:#}"),
            })?;
    }
    Ok(())
}

/// 设置主工作区与附加目录集（全量覆盖）。
pub async fn set_workspace_dirs(
    agent: &MinimalAgent,
    main: String,
    additional: Vec<String>,
) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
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
        if same_path(&p, &main_path) {
            continue;
        }
        if extra.iter().any(|x| same_path(x, &p)) {
            continue;
        }
        extra.push(p);
    }
    let prev_ws = agent.workspace();
    let was_unassigned = agent.is_unassigned_workspace();
    let had_remote = agent.is_foreground_remote();
    let main_changed = was_unassigned || !same_path(&prev_ws, &main_path);
    agent.set_workspace(main_path);
    agent.set_additional_dirs(extra);
    if main_changed || had_remote {
        agent.sessions().set_foreground_remote(None);
        agent
            .sessions()
            .unbind_foreground(agent, true)
            .map_err(|e| HostError {
                msg: format!("unbind_foreground failed: {e:#}"),
            })?;
    } else {
        agent.sessions().set_foreground_remote(None);
    }
    Ok(())
}

/// 读取当前多目录综合工作区状态（主 + 附加）。
pub fn current_workspace_dirs(agent: &MinimalAgent) -> WorkspaceDirsInfo {
    WorkspaceDirsInfo {
        main: agent.workspace().display().to_string(),
        additional: agent
            .additional_dirs()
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

#[cfg(test)]
mod tests;
