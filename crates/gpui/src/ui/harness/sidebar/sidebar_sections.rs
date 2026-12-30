//! 侧栏会话聚合快照与顶部/快捷导航/底栏结构区块渲染。

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, ObjectFit, ParentElement as _,
    StatefulInteractiveElement as _, Styled, StyledImage as _, div, img, px,
};
use zhuye_protocol::SessionInfo;

use super::sidebar_ws_grouping::{
    HiddenWorkspaces, build_workspace_groups, collect_remote_hosts_by_sid,
};
pub(crate) use super::sidebar_ws_grouping::{SidebarWsMeta, meta_is_active, path_is_active_ws};
use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_row::{PendingFlag, session_display_title};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{
    badge_pill, icon_btn_tip, named_debug_selector, pill_btn, tr, with_tooltip,
};
use crate::ui::workspace_tokens::active_workspace_path;

/// 侧栏渲染期会话过滤与聚合后的快照数据（置顶 / 工作区 / 全量历史会话）。
pub(crate) struct SidebarGroups {
    pub(crate) pinned_rows: Vec<SessionInfo>,
    pub(crate) all_sessions: Vec<SessionInfo>,
    pub(crate) ws_groups: Vec<(String, Vec<SessionInfo>)>,
    pub(crate) ws_meta: HashMap<String, SidebarWsMeta>,
    pub(crate) active_ws: Option<String>,
    pub(crate) active_ws_remote_host: Option<String>,
    pub(crate) children_map: HashMap<String, Vec<SessionInfo>>,
    pub(crate) running_ids: HashSet<String>,
    pub(crate) pending_flags: HashMap<String, PendingFlag>,
}

impl SidebarView {
    /// 聚合运行态、挂起标记、子会话映射，并生成置顶与按工作区分组后的列表。
    pub(crate) fn collect_sidebar_groups(
        &self,
        query: &str,
        pinned_set: &HashSet<String>,
        cx: &App,
    ) -> SidebarGroups {
        let mut running_ids = self.remote_running_ids.clone();
        let mut pending_flags: HashMap<String, PendingFlag> = self.remote_pending_flags.clone();
        if let Some(h) = cx.try_global::<AgentStoreHandle>() {
            let store = h.0.read(cx);
            for rid in store.background_running_ids() {
                running_ids.insert(rid);
            }
            for (pid, is_plan) in store.background_pending_sessions() {
                pending_flags.insert(
                    pid,
                    if is_plan {
                        PendingFlag::Plan
                    } else {
                        PendingFlag::Ask
                    },
                );
            }
            if let Some(fg_id) = store.state().loaded_session_id() {
                if store.state().is_session_active() {
                    running_ids.insert(fg_id.to_owned());
                }
                if store.state().pending_plan().is_some() {
                    pending_flags.insert(fg_id.to_owned(), PendingFlag::Plan);
                } else if store.state().has_blocking_takeover() {
                    pending_flags.insert(fg_id.to_owned(), PendingFlag::Ask);
                }
            }
        }

        let remote_ws_opt = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| rt.agent.foreground_remote_workspace());
        let active_ws = active_workspace_path(cx);
        let active_ws_remote_host = remote_ws_opt.as_ref().map(|(h, _)| h.clone());
        let mut remote_hosts_by_sid = collect_remote_hosts_by_sid(cx);
        for (sid, host) in &self.remote_peer_hosts {
            remote_hosts_by_sid
                .entry(sid.clone())
                .or_insert_with(|| host.clone());
        }

        let mut children_map: HashMap<String, Vec<SessionInfo>> = HashMap::new();
        let mut top_sessions: Vec<SessionInfo> = Vec::new();
        for sess in self.collect_merged_sessions(active_ws.as_deref(), cx) {
            // 修复原因/依据：分叉副本是独立可编辑会话，应与原会话同级展示，仅 subagent 子会话挂载在 children_map 下。
            if let Some(parent) = &sess.parent_session_id
                && !self.forked_ids.contains(&sess.session_id)
            {
                children_map
                    .entry(parent.to_string())
                    .or_default()
                    .push(sess);
            } else {
                top_sessions.push(sess);
            }
        }
        top_sessions.retain(|s| {
            let sid = s.session_id.to_string();
            if self.pending_only && !pending_flags.contains_key(&sid) {
                return false;
            }
            if !query.is_empty() {
                let title = session_display_title(s, cx).to_ascii_lowercase();
                let ws = s.workspace.as_deref().unwrap_or("").to_ascii_lowercase();
                return title.contains(query) || ws.contains(query) || sid.contains(query);
            }
            true
        });
        top_sessions.sort_by_key(|a| std::cmp::Reverse(a.started_at));

        let hidden_ws = HiddenWorkspaces::from_sources(&self.workspaces, &self.hidden_workspaces);
        let all_sessions: Vec<SessionInfo> = top_sessions
            .iter()
            .filter(|s| !hidden_ws.is_session_hidden(s, &remote_hosts_by_sid))
            .cloned()
            .collect();
        let (pinned_ws, aliases) = cx
            .try_global::<PreferencesStore>()
            .map(|p| {
                let s = p.snapshot();
                (
                    s.pinned_workspaces.into_iter().collect::<HashSet<_>>(),
                    s.workspace_aliases,
                )
            })
            .unwrap_or_default();
        let pinned_rows: Vec<SessionInfo> = all_sessions
            .iter()
            .filter(|s| pinned_set.contains(&s.session_id.to_string()))
            .cloned()
            .collect();
        let grouping = build_workspace_groups(
            &self.workspaces,
            &self.hidden_workspaces,
            top_sessions,
            remote_ws_opt.as_ref(),
            active_ws.as_deref(),
            active_ws_remote_host.as_deref(),
            self.pending_only,
            query,
            &pinned_ws,
            &aliases,
            &remote_hosts_by_sid,
        );
        SidebarGroups {
            pinned_rows,
            all_sessions,
            ws_groups: grouping.ws_groups,
            ws_meta: grouping.ws_meta,
            active_ws,
            active_ws_remote_host,
            children_map,
            running_ids,
            pending_flags,
        }
    }

    /// 渲染侧栏顶部（清晰雄鸡徽记 + `烛夜` + `HARNESS` 徽章 / 新建对话 / 搜索+待处理+刷新）。
    pub(crate) fn render_sidebar_header(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .border_b_1()
            .border_color(t.line)
            .child(
                div()
                    .id("sb-brand")
                    .debug_selector(|| "sb-brand".into())
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(
                        div()
                            .id("sb-brand-logo")
                            .debug_selector(|| "sb-brand-logo".into())
                            .w(px(18.0))
                            .h(px(18.0))
                            .flex_shrink_0()
                            .child(
                                img(crate::widgets::brand_logo_image())
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_base))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("app.title", cx)),
                    )
                    .child(
                        div()
                            .id("sb-harness-badge")
                            .debug_selector(|| "sb-harness-badge".into())
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.accent_bg)
                            .border_1()
                            .border_color(t.accent_line)
                            .text_size(px(10.0))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(tr("harness.brandBadge", cx)),
                    ),
            )
            .child(
                pill_btn("sb-new-chat", tr("nav.newChat", cx), true, t)
                    .w_full()
                    .justify_center()
                    .on_click(|_, _, cx| {
                        NavController::start_new_chat(cx);
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(div().flex_1().child(Input::new(&self.search_input)))
                    .child(
                        icon_btn_tip(
                            "sb-pending-filter",
                            IconName::CircleAlert,
                            self.pending_only,
                            tr("harness.sb.pendingOnly", cx),
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending_only = !this.pending_only;
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_btn_tip(
                            "sb-refresh",
                            IconName::RefreshCw,
                            false,
                            tr("sidebar.refreshSessions", cx),
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_sessions(cx))),
                    ),
            )
    }

    /// 渲染侧栏固定导航入口（内置「自动化」「插件」+ 桌面插件动态声明的 `slot = "sidebar"` 项）。
    pub(crate) fn render_sidebar_nav_strip(
        &self,
        active_route: NavRoute,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let plugin_views = crate::stores::PluginUiStore::handle(cx)
            .map(|h| {
                h.read(cx)
                    .views_for_slot(zhuye_plugin_api::ViewSlot::Sidebar)
            })
            .unwrap_or_default();
        let active_pv = NavController::entity(cx)
            .read(cx)
            .active_plugin_view
            .clone();
        let mut strip = div()
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .border_b_1()
            .border_color(t.line)
            .child(
                nav_list_row(
                    "sb-nav-auto",
                    IconName::Play,
                    tr("nav.automation", cx),
                    active_route == NavRoute::Automation,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Automation, cx)),
            )
            .child(
                nav_list_row(
                    "sb-nav-market",
                    IconName::Star,
                    tr("composer.plus.plugins", cx),
                    active_route == NavRoute::Marketplace,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Marketplace, cx)),
            );
        for (pid, view) in plugin_views {
            let is_active = active_route == NavRoute::Plugin
                && active_pv
                    .as_ref()
                    .is_some_and(|(ap, av)| ap == &pid && av == &view.id);
            let row_id = ElementId::Name(format!("sb-nav-ext:{pid}:{}", view.id).into());
            let icon = crate::ui::plugins::icon_from_name(view.icon.as_deref());
            let pid_c = pid.clone();
            let vid_c = view.id.clone();
            let hover = t.fill;
            strip = strip.child(
                div()
                    .id(row_id)
                    .w_full()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if is_active { t.accent_bg } else { t.bg_2 })
                    .border_1()
                    .border_color(if is_active { t.accent_line } else { t.bg_2 })
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(move |s| if is_active { s } else { s.bg(hover) })
                    .on_click(move |_, _, cx| {
                        NavController::open_plugin_view(pid_c.clone(), vid_c.clone(), cx);
                    })
                    .child(Icon::new(icon).size(px(14.0)).text_color(if is_active {
                        t.accent
                    } else {
                        t.fg_3
                    }))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_size(px(t.fs_sm))
                            .text_color(if is_active { t.fg } else { t.fg_2 })
                            .child(view.title),
                    ),
            );
        }
        let sb_hints = crate::stores::PluginUiStore::handle(cx)
            .map(|h| h.read(cx).ui_hints_for_slot("sidebar_panel"))
            .unwrap_or_default();
        for hint in sb_hints {
            let row_id = ElementId::Name(format!("sb-uh:{}:{}", hint.plugin, hint.id).into());
            let cmd_opt = hint.command.clone();
            let hover = t.fill;
            strip = strip.child(
                div()
                    .id(row_id)
                    .w_full()
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg_2)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| match &cmd_opt {
                        Some(cmd) => {
                            NavController::open_chat_with_prefill(format!("{cmd} "), cx);
                        }
                        None => NavController::navigate(NavRoute::Marketplace, cx),
                    })
                    .child(
                        Icon::new(IconName::Star)
                            .size(px(13.0))
                            .text_color(t.accent),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_2)
                            .child(hint.label),
                    ),
            );
        }
        strip
    }

    /// 渲染侧栏底部整行长条点击区域的设置按钮（右侧嵌当前版本号）。
    pub(crate) fn render_sidebar_footer(
        &self,
        t: &ZhuyeTheme,
        cx: &App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let fill_hover = t.fill;
        let id: ElementId = "sb-settings".into();
        let btn = with_tooltip(
            named_debug_selector(
                div()
                    .id(id.clone())
                    .w_full()
                    .h(px(34.0))
                    .px(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(move |s| s.bg(fill_hover))
                    .on_click(|_, _, cx| NavController::navigate(NavRoute::Settings, cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(IconName::Settings)
                                    .size(px(14.0))
                                    .text_color(t.fg_2),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(tr("nav.settings", cx)),
                            ),
                    )
                    .child(badge_pill(
                        format!("v{}", env!("CARGO_PKG_VERSION")),
                        t.fill,
                        t.fg_4,
                        t,
                    )),
                &id,
            ),
            tr("harness.title.settings", cx),
        );
        div()
            .id("sb-footer")
            .debug_selector(|| "sb-footer".into())
            .w_full()
            .px(px(8.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(t.line)
            .child(btn)
    }
}

fn nav_list_row(
    id: &'static str,
    icon: IconName,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    let elem_id: gpui_kit::ElementId = id.into();
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(if active { t.accent_bg } else { t.bg_2 })
            .border_1()
            .border_color(if active { t.accent_line } else { t.bg_2 })
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(move |s| if active { s } else { s.bg(hover) })
            .child(Icon::new(icon).size(px(14.0)).text_color(if active {
                t.accent
            } else {
                t.fg_3
            }))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_size(px(t.fs_sm))
                    .font_weight(if active {
                        gpui_kit::FontWeight::MEDIUM
                    } else {
                        gpui_kit::FontWeight::NORMAL
                    })
                    .text_color(if active { t.fg } else { t.fg_2 })
                    .child(label),
            ),
        &elem_id,
    )
}
