//! 前端工作区路径比对、叶目录名称提取与当前激活工作区显示令牌。

use std::path::Path;

use gpui_kit::App;
use zhuye_desktop_host::services::workspaces::same_path;

use crate::app::HostRuntime;
use crate::ui::primitives::tr;

/// 复用宿主机归一化语义比较两个工作区字符串路径（规避尾随 `/` 或大小写差异导致的误判）。
pub(crate) fn path_str_eq(a: &str, b: &str) -> bool {
    same_path(Path::new(a), Path::new(b))
}

/// 从工作区路径提取展示用目录叶名；根目录或空组件时回退完整路径展示。
pub(crate) fn workspace_leaf_name(path: &Path) -> String {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && !name.is_empty()
    {
        return name.to_string();
    }
    let raw = path.display().to_string();
    raw.rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(&raw)
        .to_string()
}

fn pending_workspace_target(cx: &App) -> Option<(Option<String>, String)> {
    cx.try_global::<crate::stores::AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).pending_workspace_target.clone())
}

/// 提取当前激活工作区完整路径字符串（优先过渡期目标工作区、前台 SSH 远端目录，其次本地激活工作区）。
pub(crate) fn active_workspace_path(cx: &App) -> Option<String> {
    if let Some((_, target)) = pending_workspace_target(cx) {
        let trimmed = target.trim();
        if !trimmed.is_empty()
            && !zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(trimmed)
        {
            return Some(trimmed.to_string());
        }
    }
    let rt = cx.try_global::<HostRuntime>()?;
    if let Some((_, cwd)) = rt.agent.foreground_remote_workspace() {
        let trimmed = cwd.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    rt.agent
        .active_workspace()
        .map(|p| p.display().to_string())
        .filter(|p| !zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(p))
}

/// 提取当前激活工作区的目录展示名（SSH 远程会话附带主机标签）；处于无归属模式时返回 `None`。
pub(crate) fn active_workspace_name(cx: &App) -> Option<String> {
    if let Some((host_opt, target)) = pending_workspace_target(cx) {
        let trimmed = target.trim();
        if !trimmed.is_empty()
            && !zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(trimmed)
        {
            let leaf = workspace_leaf_name(Path::new(trimmed));
            return match host_opt {
                Some(host) => Some(if leaf.is_empty() {
                    host
                } else {
                    format!("{leaf} ({host})")
                }),
                None => (!leaf.is_empty()).then_some(leaf),
            };
        }
    }
    let rt = cx.try_global::<HostRuntime>()?;
    if let Some((host, cwd)) = rt.agent.foreground_remote_workspace() {
        let leaf = workspace_leaf_name(Path::new(&cwd));
        return Some(if leaf.is_empty() {
            host
        } else {
            format!("{leaf} ({host})")
        });
    }
    rt.agent
        .active_workspace()
        .map(|ws| workspace_leaf_name(&ws))
        .filter(|s| !s.is_empty())
}

/// 计算工作区分组唯一键：本地工作区保持规范路径本身（兼容已有测试选择器），
/// SSH 远程工作区使用 `ssh://{host}{path}`，Tailscale 同账号 P2P 对端使用 `ts://{node_id}{path}`。
pub(crate) fn workspace_group_key(path: &str, remote_host: Option<&str>) -> String {
    let trimmed = path.trim();
    if let Some(host) = remote_host.map(str::trim).filter(|h| !h.is_empty()) {
        let norm = zhuye_desktop_host::services::workspaces::normalize_remote_path(trimmed);
        if let Some(node_id) = zhuye_desktop_host::parse_tailscale_peer_key(host) {
            if norm.starts_with('/') {
                format!("ts://{node_id}{norm}")
            } else {
                format!("ts://{node_id}/{norm}")
            }
        } else if norm.starts_with('/') {
            format!("ssh://{host}{norm}")
        } else {
            format!("ssh://{host}/{norm}")
        }
    } else {
        trimmed.to_string()
    }
}

/// 生成工作区胶囊徽章文案：`ts:<node_id>` → `TS · <short>`，其余 → `SSH · <host>`。
pub(crate) fn format_remote_workspace_badge(remote_host: &str) -> String {
    if let Some(node_id) = zhuye_desktop_host::parse_tailscale_peer_key(remote_host) {
        let short: String = node_id.chars().take(12).collect();
        format!("TS · {short}")
    } else {
        format!("SSH · {remote_host}")
    }
}

/// 当前激活工作区是否由 SSH 远程控制（含未绑定激活远端目录与已绑定远程会话）。
pub(crate) fn is_active_workspace_remote(cx: &App) -> bool {
    if let Some((host_opt, _)) = pending_workspace_target(cx) {
        return host_opt.is_some();
    }
    cx.try_global::<HostRuntime>()
        .is_some_and(|rt| rt.agent.is_foreground_remote())
}

/// 构造 `Submission.workspace` 覆盖值：过渡期目标优先（防止切目录异步未完成时误传 `Some("")`）。
pub(crate) fn submit_workspace_override_in(
    cx: &App,
    agent: &zhuye_desktop_host::state::MinimalAgent,
) -> Option<String> {
    if let Some((_, target)) = pending_workspace_target(cx) {
        let trimmed = target.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    submit_workspace_override(agent)
}

/// 构造 `Submission.workspace` 覆盖值：远程模式携带远端目录，本地无归属传空串，其余保持 `None`。
pub(crate) fn submit_workspace_override(
    agent: &zhuye_desktop_host::state::MinimalAgent,
) -> Option<String> {
    if let Some((_, cwd)) = agent.foreground_remote_workspace() {
        let trimmed = cwd.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    agent.active_workspace().is_none().then(String::new)
}

/// 渲染顶栏/标题条当前工作区名称；无宿主机或未选中工作区时使用统一 i18n 回退键。
pub(crate) fn active_workspace_label(cx: &App, unassigned_key: &str) -> String {
    active_workspace_name(cx).unwrap_or_else(|| tr(unassigned_key, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_name_and_path_eq_normalize_separators() {
        assert_eq!(workspace_leaf_name(Path::new("/tmp/my-repo")), "my-repo");
        assert_eq!(workspace_leaf_name(Path::new("/tmp/my-repo/")), "my-repo");
        assert!(path_str_eq("/tmp/a/", "/tmp/a"));
        assert!(!path_str_eq("/tmp/a", "/tmp/b"));
    }
}
