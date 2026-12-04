//! 侧栏会话生命周期异步操作（重命名 / Fork / 归档 / 删除 / 导出 Markdown）。

use std::collections::HashSet;
use std::path::Path;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, BorrowAppContext as _, Context, Global, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path;
use zhuye_desktop_host::workspace_state::same_path;
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_ws::{WS_GROUP_FOLD_LIMIT, WS_SESSION_FOLD_LIMIT};
use crate::ui::nav::{NavController, NavHandle};
use crate::ui::primitives::{tr, tr_vars};

/// 待在侧栏刷新完成后自动显露并展开的导入工作区与会话 ID 队列。
#[derive(Default)]
pub(crate) struct PendingImportReveal {
    pub(crate) workspaces: Vec<String>,
    pub(crate) sessions: Vec<String>,
}

impl Global for PendingImportReveal {}

/// 登记新近导入的工作区与会话 ID，供侧栏下一次刷新完成后取消隐藏并展开展示。
pub(crate) fn record_pending_import_reveal(
    workspaces: Vec<String>,
    sessions: Vec<String>,
    cx: &mut App,
) {
    if workspaces.is_empty() && sessions.is_empty() {
        return;
    }
    if !cx.has_global::<PendingImportReveal>() {
        cx.set_global(PendingImportReveal::default());
    }
    cx.update_global::<PendingImportReveal, _>(|pending, _| {
        for ws in workspaces {
            if !pending.workspaces.contains(&ws) {
                pending.workspaces.push(ws);
            }
        }
        for sid in sessions {
            if !pending.sessions.contains(&sid) {
                pending.sessions.push(sid);
            }
        }
    });
}

fn take_pending_import_reveal(cx: &mut App) -> (Vec<String>, Vec<String>) {
    if !cx.has_global::<PendingImportReveal>() {
        return (Vec::new(), Vec::new());
    }
    cx.update_global::<PendingImportReveal, _>(|pending, _| {
        (
            std::mem::take(&mut pending.workspaces),
            std::mem::take(&mut pending.sessions),
        )
    })
}

impl SidebarView {
    /// 当导航实体中的 `session_reload_seq` 递增时触发一次异步刷新（即使侧栏当前处于隐藏/设置页切换期间）。
    pub(crate) fn sync_nav_reload(&mut self, next_seq: u64, cx: &mut Context<Self>) {
        if next_seq != self.last_reload_seq {
            self.last_reload_seq = next_seq;
            self.refresh_sessions(cx);
        }
    }

    /// 刷新完成后显露新导入的工作区与会话（解除侧栏隐藏与默认折叠，确保用户立即可见）。
    pub(crate) fn reveal_pending_imported(&mut self, cx: &mut Context<Self>) {
        let (mut reveal_ws, reveal_sids) = take_pending_import_reveal(cx);
        if reveal_ws.is_empty() && reveal_sids.is_empty() {
            return;
        }
        let sid_set: HashSet<String> = reveal_sids.into_iter().collect();
        for sess in &self.sessions {
            if !sid_set.contains(&sess.session_id.to_string()) {
                continue;
            }
            if let Some(ws) = sess
                .workspace
                .as_deref()
                .map(str::trim)
                .filter(|w| !w.is_empty() && !is_placeholder_workspace_path(w))
                && !reveal_ws
                    .iter()
                    .any(|seen| same_path(Path::new(seen), Path::new(ws)))
            {
                reveal_ws.push(ws.to_string());
            }
        }

        for ws in &reveal_ws {
            let target = Path::new(ws);
            self.hidden_workspaces
                .retain(|hidden| !same_path(Path::new(hidden), target));
            for entry in &mut self.workspaces {
                if same_path(Path::new(&entry.path), target) {
                    entry.hidden = false;
                }
            }
            self.expanded_workspaces.insert(ws.clone());
            for sess in &self.sessions {
                if let Some(sws) = sess.workspace.as_deref().map(str::trim)
                    && !sws.is_empty()
                    && same_path(Path::new(sws), target)
                {
                    self.expanded_workspaces.insert(sws.to_string());
                }
            }
            for entry in &self.workspaces {
                let wpath = entry.path.trim();
                if !wpath.is_empty() && same_path(Path::new(wpath), target) {
                    self.expanded_workspaces.insert(wpath.to_string());
                }
            }
        }
        if !reveal_ws.is_empty() {
            self.workspaces_section_collapsed = false;
        }

        let pinned_set: HashSet<String> = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.snapshot().pinned_sessions.into_iter().collect())
            .unwrap_or_default();
        let groups = self.collect_sidebar_groups("", &pinned_set, cx);
        for (idx, (ws_key, list)) in groups.ws_groups.iter().enumerate() {
            let is_revealed = reveal_ws
                .iter()
                .any(|ws| same_path(Path::new(ws), Path::new(ws_key)));
            if !is_revealed {
                continue;
            }
            if idx >= WS_GROUP_FOLD_LIMIT {
                self.workspaces_expanded = true;
            }
            if list.len() > WS_SESSION_FOLD_LIMIT
                && list[WS_SESSION_FOLD_LIMIT..]
                    .iter()
                    .any(|s| sid_set.contains(&s.session_id.to_string()))
            {
                self.expanded_ws_sessions.insert(ws_key.clone());
            }
        }

        let has_unassigned_imported = groups.all_sessions.iter().enumerate().any(|(idx, s)| {
            let sid = s.session_id.to_string();
            let no_ws = s
                .workspace
                .as_deref()
                .map(str::trim)
                .is_none_or(|w| w.is_empty() || is_placeholder_workspace_path(w));
            sid_set.contains(&sid) && no_ws && idx >= WS_SESSION_FOLD_LIMIT
        });
        if has_unassigned_imported {
            self.sessions_section_collapsed = false;
            self.all_sessions_expanded = true;
        } else if !sid_set.is_empty() && groups.ws_groups.is_empty() {
            self.sessions_section_collapsed = false;
        }
    }

    pub(crate) fn begin_rename(
        &mut self,
        scope_key: String,
        session_id: String,
        current_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_session_key = None;
        self.rename_session_key = Some(scope_key);
        let rename_ph = tr("sidebar.renamePrompt", cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current_title)
                .placeholder(rename_ph)
        });
        input.update(cx, |st, cx| st.focus(window, cx));
        cx.subscribe(&input, move |this, ent, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let next_name = ent.read(cx).value().to_string();
                this.commit_rename(session_id.clone(), next_name, cx);
            }
        })
        .detach();
        self.rename_input = Some(input);
        cx.notify();
    }

    pub(crate) fn commit_rename(
        &mut self,
        session_id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.rename_session_key = None;
        self.rename_input = None;
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            cx.notify();
            return;
        }
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::sessions::rename_session(&agent, tid, &trimmed).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Ok(())) = res {
                    this.refresh_sessions(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn fork_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::sessions::fork_session(&agent, tid, None, None).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Ok(child)) = res {
                    NavController::open_session(child, cx);
                    this.refresh_sessions(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn archive_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(async move { services::sessions::archive_session(&agent, tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(nav) = cx.try_global::<NavHandle>().cloned()
                    && nav.0.read(cx).active_session_id.as_deref() == Some(session_id.as_str())
                {
                    NavController::go_home(cx);
                }
                this.refresh_sessions(cx);
            });
        })
        .detach();
    }

    pub(crate) fn delete_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(async move { services::sessions::delete_session(&agent, tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(nav) = cx.try_global::<NavHandle>().cloned()
                    && nav.0.read(cx).active_session_id.as_deref() == Some(session_id.as_str())
                {
                    NavController::go_home(cx);
                }
                this.refresh_sessions(cx);
            });
        })
        .detach();
    }

    pub(crate) fn export_markdown(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let store_h = cx.try_global::<AgentStoreHandle>().cloned();
        cx.spawn(async move |_, cx| {
            let res = host
                .tokio
                .spawn(async move { services::export::export_session_markdown(tid).await })
                .await;
            if let Some(h) = store_h {
                h.0.update(cx, |store, cx| {
                    let msg = match res {
                        Ok(Ok(out)) => tr_vars("sidebar.exportOk", &[("path", out.path)], cx),
                        Ok(Err(e)) => tr_vars("sidebar.exportErr", &[("err", e.msg)], cx),
                        Err(e) => tr_vars("sidebar.exportErr", &[("err", e.to_string())], cx),
                    };
                    crate::stores::reducer::push_toast(&mut store.state, ToastKind::Info, msg);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
