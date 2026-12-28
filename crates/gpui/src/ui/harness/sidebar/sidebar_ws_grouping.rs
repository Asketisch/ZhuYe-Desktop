//! 侧栏工作区分组聚合与远程 SSH/本地双模活跃判定辅助模块。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use gpui_kit::App;
use zhuye_desktop_host::services::workspaces::{
    WorkspaceInfo, is_placeholder_workspace_path, normalize_remote_path, same_path,
};
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::ui::workspace_tokens::workspace_group_key;

/// 侧栏单条工作区分组的元数据（支持本机与 SSH 远程控制工作区）。
#[derive(Debug, Clone)]
pub(crate) struct SidebarWsMeta {
    pub(crate) key: String,
    pub(crate) path: String,
    pub(crate) remote_host: Option<String>,
    pub(crate) label: String,
}

/// 聚合前后台内存会话与宿主远程摘要，构建 `session_id -> remote_host` 映射。
pub(crate) fn collect_remote_hosts_by_sid(cx: &App) -> HashMap<String, String> {
    let mut map = cx
        .try_global::<AgentStoreHandle>()
        .map(|h| h.0.read(cx).remote_host_by_session())
        .unwrap_or_default();
    if let Some(rt) = cx.try_global::<HostRuntime>() {
        for sum in rt.agent.remote_session_summaries() {
            map.entry(sum.session_id).or_insert(sum.host);
        }
    }
    map
}

/// 构建侧栏工作区分组的结果结构。
pub(crate) struct WorkspaceGroupingOutput {
    pub(crate) ws_groups: Vec<(String, Vec<SessionInfo>)>,
    pub(crate) ws_meta: HashMap<String, SidebarWsMeta>,
}

/// 已隐藏/已移除工作区集合（同时支持键精确匹配与本地规范路径 `same_path` 匹配）。
pub(crate) struct HiddenWorkspaces {
    keys: HashSet<String>,
    local_paths: Vec<String>,
}

impl HiddenWorkspaces {
    pub(crate) fn from_sources(
        workspaces: &[WorkspaceInfo],
        hidden_workspaces: &HashSet<String>,
    ) -> Self {
        let mut keys: HashSet<String> = workspaces
            .iter()
            .filter(|w| w.hidden)
            .map(|w| workspace_group_key(&w.path, w.remote_host.as_deref()))
            .collect();
        keys.extend(hidden_workspaces.iter().cloned());
        let mut local_paths: Vec<String> = workspaces
            .iter()
            .filter(|w| w.hidden && w.remote_host.is_none())
            .map(|w| w.path.clone())
            .collect();
        for k in hidden_workspaces {
            if !k.starts_with("ssh://") && !k.starts_with("ts://") {
                local_paths.push(k.clone());
            }
        }
        Self { keys, local_paths }
    }

    pub(crate) fn contains_key(&self, key: &str, local_path: Option<&str>) -> bool {
        if self.keys.contains(key) {
            return true;
        }
        if let Some(p) = local_path {
            return self
                .local_paths
                .iter()
                .any(|h| same_path(Path::new(h), Path::new(p)));
        }
        false
    }

    pub(crate) fn is_session_hidden(
        &self,
        sess: &SessionInfo,
        remote_hosts_by_sid: &HashMap<String, String>,
    ) -> bool {
        let Some(ws_path) = sess
            .workspace
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty() && !is_placeholder_workspace_path(w))
        else {
            return false;
        };
        let sid = sess.session_id.to_string();
        let host_opt = remote_hosts_by_sid.get(&sid).map(String::as_str);
        let ws_key = workspace_group_key(ws_path, host_opt);
        self.contains_key(&ws_key, host_opt.is_none().then_some(ws_path))
    }
}

/// 构建侧栏工作区分组列表及对应元数据索引（隔离同路径的本机/远端及多主机目录）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_workspace_groups(
    workspaces: &[WorkspaceInfo],
    hidden_workspaces: &HashSet<String>,
    top_sessions: Vec<SessionInfo>,
    remote_ws_opt: Option<&(String, String)>,
    active_ws: Option<&str>,
    active_ws_remote_host: Option<&str>,
    pending_only: bool,
    query: &str,
    pinned_ws: &HashSet<String>,
    aliases: &BTreeMap<String, String>,
    remote_hosts_by_sid: &HashMap<String, String>,
) -> WorkspaceGroupingOutput {
    let hidden_ws = HiddenWorkspaces::from_sources(workspaces, hidden_workspaces);

    let mut grouped: BTreeMap<String, Vec<SessionInfo>> = BTreeMap::new();
    let mut ws_meta: HashMap<String, SidebarWsMeta> = HashMap::new();
    for sess in top_sessions {
        let Some(ws_path) = sess
            .workspace
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty() && !is_placeholder_workspace_path(w))
            .map(str::to_string)
        else {
            continue;
        };
        let sid = sess.session_id.to_string();
        let host_opt = remote_hosts_by_sid.get(&sid).map(String::as_str);
        let ws_key = workspace_group_key(&ws_path, host_opt);
        if hidden_ws.contains_key(&ws_key, host_opt.is_none().then_some(ws_path.as_str())) {
            continue;
        }
        ws_meta
            .entry(ws_key.clone())
            .or_insert_with(|| SidebarWsMeta {
                key: ws_key.clone(),
                path: ws_path.clone(),
                remote_host: host_opt.map(str::to_string),
                label: String::new(),
            });
        grouped.entry(ws_key).or_default().push(sess);
    }

    if !pending_only {
        let mut register_ws = |path: &str, label: &str, remote_host: Option<&str>| {
            let trimmed = path.trim();
            if trimmed.is_empty() || is_placeholder_workspace_path(trimmed) {
                return;
            }
            let key = workspace_group_key(trimmed, remote_host);
            if hidden_ws.contains_key(&key, remote_host.is_none().then_some(trimmed)) {
                return;
            }
            if !query.is_empty() {
                let alias = aliases
                    .get(&key)
                    .or_else(|| aliases.get(trimmed))
                    .map(String::as_str)
                    .unwrap_or("");
                let host_txt = remote_host.unwrap_or("");
                let match_p = trimmed.to_ascii_lowercase().contains(query)
                    || label.to_ascii_lowercase().contains(query)
                    || alias.to_ascii_lowercase().contains(query)
                    || host_txt.to_ascii_lowercase().contains(query);
                if !match_p {
                    return;
                }
            }
            ws_meta
                .entry(key.clone())
                .and_modify(|m| {
                    if !label.trim().is_empty() {
                        m.label = label.to_string();
                    }
                })
                .or_insert_with(|| SidebarWsMeta {
                    key: key.clone(),
                    path: trimmed.to_string(),
                    remote_host: remote_host.map(str::to_string),
                    label: label.to_string(),
                });
            grouped.entry(key).or_default();
        };
        if let Some((rhost, rcwd)) = remote_ws_opt {
            register_ws(rcwd, "", Some(rhost.as_str()));
        } else if let Some(cur) = active_ws {
            register_ws(cur, "", None);
        }
        for ws in workspaces {
            if !ws.hidden {
                register_ws(&ws.path, &ws.label, ws.remote_host.as_deref());
            }
        }
    }

    let mut ws_groups: Vec<(String, Vec<SessionInfo>)> = grouped.into_iter().collect();
    ws_groups.sort_by(|a, b| {
        let a_pin = pinned_ws.contains(&a.0);
        let b_pin = pinned_ws.contains(&b.0);
        let a_cur = ws_meta
            .get(&a.0)
            .is_some_and(|m| meta_is_active(active_ws, active_ws_remote_host, m));
        let b_cur = ws_meta
            .get(&b.0)
            .is_some_and(|m| meta_is_active(active_ws, active_ws_remote_host, m));
        b_pin
            .cmp(&a_pin)
            .then_with(|| b_cur.cmp(&a_cur))
            .then_with(|| a.0.cmp(&b.0))
    });

    WorkspaceGroupingOutput { ws_groups, ws_meta }
}

/// 判定工作区分组元数据是否匹配当前激活工作区（区分本地与 SSH 远程主机）。
pub(crate) fn meta_is_active(
    active_ws: Option<&str>,
    active_remote_host: Option<&str>,
    meta: &SidebarWsMeta,
) -> bool {
    match (active_remote_host, meta.remote_host.as_deref()) {
        (Some(ah), Some(mh)) => {
            ah == mh
                && active_ws.is_some_and(|cur| {
                    normalize_remote_path(cur) == normalize_remote_path(&meta.path)
                })
        }
        (None, None) => path_is_active_ws(active_ws, &meta.path),
        _ => false,
    }
}

/// 判定给定路径是否为当前激活的工作区目录（支持符号链接等价比对）。
pub(crate) fn path_is_active_ws(active_ws: Option<&str>, ws_path: &str) -> bool {
    active_ws.is_some_and(|cur| cur == ws_path || same_path(Path::new(cur), Path::new(ws_path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_session(ws: Option<&str>) -> SessionInfo {
        SessionInfo {
            session_id: zhuye_protocol::ThreadId::new(),
            parent_session_id: None,
            model: "test".into(),
            started_at: chrono::Utc::now(),
            message_count: 1,
            title: None,
            workspace: ws.map(str::to_string),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_usd: None,
        }
    }

    #[test]
    fn hidden_workspaces_hides_bound_sessions_and_keeps_unbound() {
        let local_hidden = WorkspaceInfo {
            path: "/ws/removed".into(),
            label: "removed".into(),
            last_used: 0,
            session_count: 1,
            hidden: true,
            remote_host: None,
        };
        let remote_hidden = WorkspaceInfo {
            path: "/srv/app".into(),
            label: "app".into(),
            last_used: 0,
            session_count: 1,
            hidden: true,
            remote_host: Some("devbox".into()),
        };
        let hidden =
            HiddenWorkspaces::from_sources(&[local_hidden, remote_hidden], &HashSet::new());
        let s_local = mk_session(Some("/ws/removed"));
        let s_other = mk_session(Some("/ws/kept"));
        let s_unbound = mk_session(None);
        let s_remote = mk_session(Some("/srv/app"));
        let mut remote_map = HashMap::new();
        remote_map.insert(s_remote.session_id.to_string(), "devbox".into());

        assert!(hidden.is_session_hidden(&s_local, &remote_map));
        assert!(hidden.is_session_hidden(&s_remote, &remote_map));
        assert!(!hidden.is_session_hidden(&s_other, &remote_map));
        assert!(!hidden.is_session_hidden(&s_unbound, &remote_map));
    }
}
