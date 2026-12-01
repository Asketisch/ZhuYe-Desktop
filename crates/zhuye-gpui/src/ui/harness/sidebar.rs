//! 左侧可折叠会话导航侧栏容器（固定入口 + 置顶会话 + 按工作区分组）。

use std::collections::HashSet;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::PreferencesStore;
use crate::theme::tokens::SIDEBAR_WIDTH;
use crate::ui::nav::NavController;
use crate::ui::primitives::{theme, tr};

/// 左侧可折叠会话侧栏视图。
pub struct SidebarView {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) pending_only: bool,
    pub(crate) sessions: Vec<SessionInfo>,
    pub(crate) loading: bool,
    pub(crate) last_reload_seq: u64,
    pub(crate) collapsed_workspaces: HashSet<String>,
    pub(crate) collapsed_sub_parents: HashSet<String>,
    pub(crate) expanded_sub_parents: HashSet<String>,
    pub(crate) menu_session_id: Option<String>,
    pub(crate) rename_session_id: Option<String>,
    pub(crate) rename_input: Option<Entity<InputState>>,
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

        let mut this = Self {
            search_input,
            pending_only: false,
            sessions: Vec::new(),
            loading: false,
            last_reload_seq: 0,
            collapsed_workspaces: HashSet::new(),
            collapsed_sub_parents: HashSet::new(),
            expanded_sub_parents: HashSet::new(),
            menu_session_id: None,
            rename_session_id: None,
            rename_input: None,
        };
        this.refresh_sessions(cx);
        this
    }

    /// 异步拉取最近会话列表（limit=120）。
    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.loading = true;
        cx.spawn(async move |weak, cx| {
            let list = host
                .tokio
                .spawn(async move {
                    services::sessions::list_sessions(None, Some(120), Some(0)).unwrap_or_default()
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                this.sessions = list;
                this.loading = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SidebarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let nav = NavController::entity(cx).read(cx).clone();
        if nav.session_reload_seq != self.last_reload_seq {
            self.last_reload_seq = nav.session_reload_seq;
            self.refresh_sessions(cx);
        }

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
        let fill_hover = t.fill;

        let mut group_elements = Vec::new();
        for (ws_path, list) in groups.ws_groups {
            let collapsed = self.collapsed_workspaces.contains(&ws_path) && query.is_empty();
            let ws_label = ws_path
                .rsplit(['/', '\\'])
                .find(|s| !s.is_empty())
                .unwrap_or(&ws_path)
                .to_string();
            let ws_toggle = ws_path.clone();
            let mut rows = Vec::new();
            if !collapsed {
                for sess in &list {
                    let is_pinned = pinned_set.contains(&sess.session_id.to_string());
                    rows.push(self.render_session_row(
                        sess,
                        active_id.as_deref(),
                        &groups.children_map,
                        &groups.running_ids,
                        &groups.pending_flags,
                        is_pinned,
                        &t,
                        cx,
                    ));
                }
            }
            group_elements.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .id(gpui_kit::SharedString::from(format!("sb-ws-{ws_path}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(6.0))
                            .py(px(3.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.collapsed_workspaces.remove(&ws_toggle) {
                                    this.collapsed_workspaces.insert(ws_toggle.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg_3)
                                    .child(
                                        Icon::new(if collapsed {
                                            IconName::ChevronRight
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .size(px(11.0))
                                        .text_color(t.fg_4),
                                    )
                                    .child(ws_label),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs - 1.0))
                                    .text_color(t.fg_4)
                                    .child(list.len().to_string()),
                            ),
                    )
                    .children(rows),
            );
        }

        let mut pinned_elements = Vec::new();
        for sess in &groups.pinned_rows {
            pinned_elements.push(self.render_session_row(
                sess,
                active_id.as_deref(),
                &groups.children_map,
                &groups.running_ids,
                &groups.pending_flags,
                true,
                &t,
                cx,
            ));
        }

        div()
            .id("zhuye-sidebar")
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
                    .gap(px(8.0))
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
                    .children(group_elements),
            )
            .child(self.render_sidebar_footer(&t, cx))
    }
}
