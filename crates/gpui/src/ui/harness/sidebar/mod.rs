//! 左侧可折叠会话导航侧栏容器（固定入口 + 置顶会话 + 可折叠工作区与全部历史会话）。

#[cfg(all(test, feature = "test-support"))]
mod sidebar_isolation_tests;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_live_sync_tests;
pub mod sidebar_ops;
pub mod sidebar_row;
pub mod sidebar_sections;
pub mod sidebar_ws;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_ws_fold_tests;
pub mod sidebar_ws_grouping;
pub mod sidebar_ws_ops;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_ws_remote_tests;
pub mod sidebar_ws_row;
#[cfg(all(test, feature = "test-support"))]
mod sidebar_ws_tests;
use std::collections::HashSet;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::workspaces::WorkspaceInfo;
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::{AgentStoreHandle, PreferencesStore, ShellUiHandle};
use crate::theme::tokens::{RADIUS_XS, SIDEBAR_WIDTH, ZhuyeTheme};
use crate::ui::harness::sidebar_sections::SidebarGroups;
use crate::ui::harness::sidebar_ws::WS_SESSION_FOLD_LIMIT;
use crate::ui::nav::NavController;
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr, with_tooltip};

pub(crate) type SidebarLiveKey = (Option<String>, bool, bool, Vec<String>, usize, usize);

fn sidebar_live_key(store: &crate::stores::AgentStore) -> SidebarLiveKey {
    let fg_running = store.state().is_session_active();
    let fg_has_turns = !store.state().turns().is_empty();
    let mut bg_ids = store.background_running_ids();
    bg_ids.sort();
    let pending = store.total_pending_interaction_count();
    let live_count = store.live_session_count();
    (
        store.state().loaded_session_id().map(str::to_owned),
        fg_running,
        fg_has_turns,
        bg_ids,
        pending,
        live_count,
    )
}

/// 左侧可折叠会话侧栏视图。
pub struct SidebarView {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) pending_only: bool,
    pub(crate) sessions: Vec<SessionInfo>,
    pub(crate) remote_peer_sessions: Vec<SessionInfo>,
    pub(crate) remote_peer_hosts: std::collections::HashMap<String, String>,
    pub(crate) remote_running_ids: HashSet<String>,
    pub(crate) remote_pending_flags:
        std::collections::HashMap<String, crate::ui::harness::sidebar_row::PendingFlag>,
    pub(crate) forked_ids: HashSet<zhuye_protocol::ThreadId>,
    pub(crate) loading: bool,
    pub(crate) refresh_seq: u64,
    pub(crate) last_reload_seq: u64,
    pub(crate) last_activation_refresh_at: Option<std::time::Instant>,
    pub(crate) last_live_key: SidebarLiveKey,
    pub(crate) last_plugin_ui_rev: u64,
    pub(crate) workspaces_section_collapsed: bool,
    pub(crate) workspaces_expanded: bool,
    pub(crate) sessions_section_collapsed: bool,
    pub(crate) all_sessions_expanded: bool,
    pub(crate) expanded_workspaces: HashSet<String>,
    pub(crate) collapsed_sub_parents: HashSet<String>,
    pub(crate) expanded_sub_parents: HashSet<String>,
    pub(crate) expanded_ws_sessions: HashSet<String>,
    pub(crate) hidden_workspaces: HashSet<String>,
    pub(crate) menu_session_key: Option<String>,
    pub(crate) menu_workspace_path: Option<String>,
    pub(crate) add_ws_menu_open: bool,
    pub(crate) rename_session_key: Option<String>,
    pub(crate) rename_input: Option<Entity<InputState>>,
    pub(crate) rename_workspace_path: Option<String>,
    pub(crate) rename_workspace_input: Option<Entity<InputState>>,
    pub(crate) workspaces: Vec<WorkspaceInfo>,
}

impl SidebarView {
    /// 构造左侧会话导航侧栏并触发首次会话列表加载。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_ph = tr("sidebar.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(search_ph));
        cx.subscribe(&search_input, |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        // 监听语言切换，实时刷新搜索框占位符
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("sidebar.searchPlaceholder", cx);
            this.search_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        let nav = NavController::entity(cx);
        let initial_reload_seq = nav.read(cx).session_reload_seq;
        cx.observe(&nav, |this, nav_ent, cx| {
            let seq = nav_ent.read(cx).session_reload_seq;
            this.sync_nav_reload(seq, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            this.maybe_refresh_on_window_activation(window.is_window_active(), cx);
        })
        .detach();
        let last_live_key =
            if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
                let init_key = sidebar_live_key(store.read(cx));
                cx.observe(&store, |this, ent, cx| {
                    let next = sidebar_live_key(ent.read(cx));
                    if this.last_live_key != next {
                        this.last_live_key = next;
                        cx.notify();
                    }
                })
                .detach();
                init_key
            } else {
                (None, false, false, Vec::new(), 0, 0)
            };

        if let Some(pu) = crate::stores::PluginUiStore::handle(cx) {
            cx.observe(&pu, |_, _, cx| cx.notify()).detach();
        }
        let last_plugin_ui_rev =
            if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
                let init_rev = shell.read(cx).plugin_ui_rev;
                cx.observe(&shell, |this, ent, cx| {
                    let rev = ent.read(cx).plugin_ui_rev;
                    if this.last_plugin_ui_rev != rev {
                        this.last_plugin_ui_rev = rev;
                        cx.notify();
                    }
                })
                .detach();
                init_rev
            } else {
                0
            };

        let mut this = Self {
            search_input,
            pending_only: false,
            sessions: Vec::new(),
            remote_peer_sessions: Vec::new(),
            remote_peer_hosts: std::collections::HashMap::new(),
            remote_running_ids: HashSet::new(),
            remote_pending_flags: std::collections::HashMap::new(),
            forked_ids: HashSet::new(),
            loading: false,
            refresh_seq: 0,
            last_reload_seq: initial_reload_seq,
            last_activation_refresh_at: Some(std::time::Instant::now()),
            last_live_key,
            last_plugin_ui_rev,
            workspaces_section_collapsed: false,
            workspaces_expanded: false,
            sessions_section_collapsed: false,
            all_sessions_expanded: false,
            expanded_workspaces: HashSet::new(),
            collapsed_sub_parents: HashSet::new(),
            expanded_sub_parents: HashSet::new(),
            expanded_ws_sessions: HashSet::new(),
            hidden_workspaces: HashSet::new(),
            menu_session_key: None,
            menu_workspace_path: None,
            add_ws_menu_open: false,
            rename_session_key: None,
            rename_input: None,
            rename_workspace_path: None,
            rename_workspace_input: None,
            workspaces: Vec::new(),
        };
        this.refresh_sessions(cx);
        this
    }

    /// 异步拉取全量会话列表、分叉会话 ID 集、已登记工作区及 Tailscale 远端工作区实时/历史会话。
    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.refresh_seq = self.refresh_seq.wrapping_add(1);
        let req_seq = self.refresh_seq;
        self.loading = true;
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let (list, forked_ids, workspaces, remote_entries) = host
                .spawn(async move {
                    let list =
                        services::sessions::list_sessions(None, None, Some(0)).unwrap_or_default();
                    let forked = services::sessions::list_forked_session_ids(&list);
                    let workspaces =
                        services::workspaces::list_workspaces(&agent).unwrap_or_default();
                    let mut remote_entries = Vec::new();
                    if services::connect::is_remote_extension_ready(&agent) {
                        let ts_targets: Vec<(String, String)> = workspaces
                            .iter()
                            .filter(|w| !w.hidden)
                            .filter_map(|w| {
                                let host_key = w.remote_host.as_deref()?;
                                zhuye_desktop_host::parse_tailscale_peer_key(host_key)?;
                                Some((host_key.to_string(), w.path.clone()))
                            })
                            .collect();
                        if !ts_targets.is_empty() {
                            let futs = ts_targets.into_iter().map(|(host_key, ws_path)| {
                                let agent_c = agent.clone();
                                async move {
                                    services::connect::list_remote_workspace_sessions(
                                        &agent_c, &host_key, &ws_path,
                                    )
                                    .await
                                    .unwrap_or_default()
                                }
                            });
                            for batch in futures::future::join_all(futs).await {
                                remote_entries.extend(batch);
                            }
                        }
                    }
                    (list, forked, workspaces, remote_entries)
                })
                .await
                .unwrap_or_default();
            let mut remote_peer_sessions = Vec::with_capacity(remote_entries.len());
            let mut remote_peer_hosts = std::collections::HashMap::new();
            let mut remote_running_ids = HashSet::new();
            let mut remote_pending_flags = std::collections::HashMap::new();
            for entry in remote_entries {
                let sid_str = entry.info.session_id.to_string();
                remote_peer_hosts.insert(sid_str.clone(), entry.host_key);
                if entry.running {
                    remote_running_ids.insert(sid_str.clone());
                }
                if entry.pending_count > 0 {
                    remote_pending_flags
                        .insert(sid_str, crate::ui::harness::sidebar_row::PendingFlag::Ask);
                }
                remote_peer_sessions.push(entry.info);
            }
            let _ = weak.update(cx, |this, cx| {
                if this.refresh_seq != req_seq {
                    return;
                }
                this.sessions = list;
                this.remote_peer_sessions = remote_peer_sessions;
                this.remote_peer_hosts = remote_peer_hosts;
                this.remote_running_ids = remote_running_ids;
                this.remote_pending_flags = remote_pending_flags;
                this.forked_ids = forked_ids;
                this.workspaces = workspaces;
                this.loading = false;
                this.reveal_pending_imported(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// 渲染工作区下方的可折叠「会话」历史总览区（展示全部历史会话 + 右侧创建无工作区会话入口）。
    pub(crate) fn render_sessions_section(
        &mut self,
        groups: &SidebarGroups,
        active_id: Option<&str>,
        query: &str,
        pinned_set: &HashSet<String>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let sec_collapsed = self.sessions_section_collapsed && query.is_empty();
        let expanded = self.all_sessions_expanded || !query.is_empty();
        let list = &groups.all_sessions;
        let shown: &[SessionInfo] = if expanded || list.len() <= WS_SESSION_FOLD_LIMIT {
            list
        } else {
            &list[..WS_SESSION_FOLD_LIMIT]
        };
        let hover = t.fill;

        let header = div()
            .id("sb-sessions-header")
            .debug_selector(|| "sb-sessions-header".into())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.0))
            .child(with_tooltip(
                named_debug_selector(
                    div()
                        .id("sb-sessions-toggle")
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_XS))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sessions_section_collapsed = !this.sessions_section_collapsed;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_3)
                                .child(tr("harness.sb.sessions", cx)),
                        )
                        .child(
                            Icon::new(if sec_collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size(px(12.0))
                            .text_color(t.fg_4),
                        ),
                    &ElementId::from("sb-sessions-toggle"),
                ),
                tr("sidebar.section.toggleSessions", cx),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        icon_btn_tip(
                            "sb-import-sessions",
                            gpui_kit::assets::IconName::Download,
                            false,
                            tr("palette.item.goImport", cx),
                            t,
                        )
                        .w(px(22.0))
                        .h(px(22.0))
                        .on_click(|_, window, cx| {
                            crate::ui::harness::import_dialog::open_import_sessions_dialog(
                                window, cx,
                            );
                        }),
                    )
                    .child(
                        icon_btn_tip(
                            "sb-new-unassigned-chat",
                            gpui_kit::assets::IconName::MessageCirclePlus,
                            false,
                            tr("sidebar.newUnassignedChat", cx),
                            t,
                        )
                        .w(px(22.0))
                        .h(px(22.0))
                        .on_click(cx.listener(|this, _, _, cx| this.new_unassigned_chat(cx))),
                    ),
            );

        let mut rows: Vec<AnyElement> = Vec::new();
        if !sec_collapsed {
            for sess in shown {
                let is_pinned = pinned_set.contains(&sess.session_id.to_string());
                rows.push(
                    self.render_session_row(
                        sess,
                        "all",
                        active_id,
                        &groups.children_map,
                        &groups.running_ids,
                        &groups.pending_flags,
                        is_pinned,
                        t,
                        cx,
                    )
                    .into_any_element(),
                );
            }
            if list.len() > WS_SESSION_FOLD_LIMIT && query.is_empty() {
                let label = tr(
                    if expanded {
                        "sidebar.group.showLess"
                    } else {
                        "sidebar.group.showMore"
                    },
                    cx,
                )
                .to_string();
                rows.push(
                    Self::render_fold_toggle_row(
                        ElementId::from("sb-sessions-show-more"),
                        label,
                        |this, _, _, cx| {
                            this.all_sessions_expanded = !this.all_sessions_expanded;
                            cx.notify();
                        },
                        t,
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }

        div()
            .id("sb-sessions-section")
            .debug_selector(|| "sb-sessions-section".into())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(header)
            .when(!sec_collapsed && rows.is_empty() && !self.loading, |el| {
                el.child(
                    div()
                        .px(px(6.0))
                        .py(px(3.0))
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(tr("sidebar.empty", cx)),
                )
            })
            .children(rows)
    }
}

impl Render for SidebarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let nav = NavController::entity(cx).read(cx).clone();
        self.sync_nav_reload(nav.session_reload_seq, cx);

        let active_id = nav.active_session_id.clone();
        let query = self
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let pinned_set: HashSet<String> = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.snapshot().pinned_sessions.into_iter().collect())
            .unwrap_or_default();

        let groups = self.collect_sidebar_groups(&query, &pinned_set, cx);
        let pinned_elements = groups
            .pinned_rows
            .iter()
            .map(|sess| {
                self.render_session_row(
                    sess,
                    "pin",
                    active_id.as_deref(),
                    &groups.children_map,
                    &groups.running_ids,
                    &groups.pending_flags,
                    true,
                    &t,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        let workspaces_section = self.render_workspaces_section(
            &groups,
            active_id.as_deref(),
            &query,
            &pinned_set,
            &t,
            cx,
        );
        let sessions_section = self.render_sessions_section(
            &groups,
            active_id.as_deref(),
            &query,
            &pinned_set,
            &t,
            cx,
        );

        div()
            .id("zhuye-sidebar")
            .debug_selector(|| "zhuye-sidebar".into())
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(t.bg_2)
            .border_r_1()
            .border_color(t.line)
            .child(self.render_sidebar_header(&t, cx))
            .child(self.render_sidebar_nav_strip(nav.route, &t, cx))
            .child(
                div()
                    .id("sb-session-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(!pinned_elements.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg_4)
                                        .child(tr("sidebar.pinned", cx)),
                                )
                                .children(pinned_elements),
                        )
                    })
                    .when(self.loading && self.sessions.is_empty(), |this| {
                        this.child(
                            div()
                                .p(px(12.0))
                                .text_size(px(t.fs_sm))
                                .text_color(t.fg_4)
                                .child(tr("chat.loading", cx)),
                        )
                    })
                    .child(workspaces_section)
                    .child(sessions_section),
            )
            .child(self.render_sidebar_footer(&t, cx))
    }
}
