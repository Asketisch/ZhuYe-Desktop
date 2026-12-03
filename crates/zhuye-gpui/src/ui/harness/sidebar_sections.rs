//! 侧栏会话聚合快照与顶部/快捷导航/底栏结构区块渲染。

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, ElementId, InteractiveElement as _, ObjectFit, ParentElement as _,
    StatefulInteractiveElement as _, Styled, StyledImage as _, div, img, px,
};
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::stores::types::TurnRunStatus;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_row::{PendingFlag, session_display_title};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{
    badge_pill, icon_btn_tip, named_debug_selector, pill_btn, tr, with_tooltip,
};

/// 侧栏渲染期会话过滤与聚合后的快照数据（置顶 / 工作区 / 全量历史会话）。
pub(crate) struct SidebarGroups {
    pub(crate) pinned_rows: Vec<SessionInfo>,
    pub(crate) all_sessions: Vec<SessionInfo>,
    pub(crate) ws_groups: Vec<(String, Vec<SessionInfo>)>,
    pub(crate) active_ws: Option<String>,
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
        let mut running_ids = HashSet::new();
        let mut pending_flags: HashMap<String, PendingFlag> = HashMap::new();
        if let Some(h) = cx.try_global::<AgentStoreHandle>() {
            let store = h.0.read(cx);
            for rid in store.background.running_ids() {
                running_ids.insert(rid);
            }
            if let Some(fg_id) = &store.state.loaded_session_id {
                if store
                    .state
                    .turns
                    .iter()
                    .any(|tn| tn.status == TurnRunStatus::Streaming)
                    || store
                        .state
                        .background_tasks
                        .iter()
                        .any(|bg| crate::stores::aux_types::is_background_task_active(bg.status))
                {
                    running_ids.insert(fg_id.clone());
                }
                if store.state.pending_plan.is_some() {
                    pending_flags.insert(fg_id.clone(), PendingFlag::Plan);
                } else if !store.state.pending_approvals.is_empty()
                    || !store.state.pending_questions.is_empty()
                    || !store.state.pending_ask_user.is_empty()
                    || !store.state.pending_elicitations.is_empty()
                {
                    pending_flags.insert(fg_id.clone(), PendingFlag::Ask);
                }
            }
        }

        let mut children_map: HashMap<String, Vec<SessionInfo>> = HashMap::new();
        let mut top_sessions: Vec<SessionInfo> = Vec::new();
        for sess in &self.sessions {
            if let Some(parent) = &sess.parent_session_id {
                children_map
                    .entry(parent.to_string())
                    .or_default()
                    .push(sess.clone());
            } else {
                top_sessions.push(sess.clone());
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

        let (pinned_ws, aliases) = cx
            .try_global::<PreferencesStore>()
            .map(|p| {
                let snap = p.snapshot();
                (
                    snap.pinned_workspaces.into_iter().collect::<HashSet<_>>(),
                    snap.workspace_aliases,
                )
            })
            .unwrap_or_default();
        let mut hidden_ws: HashSet<String> = self
            .workspaces
            .iter()
            .filter(|w| w.hidden)
            .map(|w| w.path.clone())
            .collect();
        hidden_ws.extend(self.hidden_workspaces.iter().cloned());

        let pinned_rows: Vec<SessionInfo> = top_sessions
            .iter()
            .filter(|s| pinned_set.contains(&s.session_id.to_string()))
            .cloned()
            .collect();
        let all_sessions = top_sessions.clone();

        let mut grouped: BTreeMap<String, Vec<SessionInfo>> = BTreeMap::new();
        for sess in top_sessions {
            let Some(ws_key) = sess
                .workspace
                .as_deref()
                .map(str::trim)
                .filter(|w| {
                    !w.is_empty()
                        && !zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(
                            w,
                        )
                })
                .map(str::to_string)
            else {
                continue;
            };
            if hidden_ws.contains(&ws_key) {
                continue;
            }
            grouped.entry(ws_key).or_default().push(sess);
        }

        let active_ws = cx
            .try_global::<HostRuntime>()
            .and_then(|rt| rt.agent.active_workspace())
            .map(|p| p.display().to_string())
            .filter(|p| {
                !zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(p)
            });

        if !self.pending_only {
            let mut register_ws = |path: &str, label: &str| {
                let trimmed = path.trim();
                if trimmed.is_empty()
                    || zhuye_desktop_host::services::workspaces::is_placeholder_workspace_path(
                        trimmed,
                    )
                    || hidden_ws.contains(trimmed)
                {
                    return;
                }
                if !query.is_empty() {
                    let alias = aliases.get(trimmed).map(String::as_str).unwrap_or("");
                    let match_p = trimmed.to_ascii_lowercase().contains(query)
                        || label.to_ascii_lowercase().contains(query)
                        || alias.to_ascii_lowercase().contains(query);
                    if !match_p {
                        return;
                    }
                }
                grouped.entry(trimmed.to_string()).or_default();
            };
            if let Some(cur) = active_ws.as_deref() {
                register_ws(cur, "");
            }
            for ws in &self.workspaces {
                if !ws.hidden {
                    register_ws(&ws.path, &ws.label);
                }
            }
        }

        let mut ws_groups: Vec<(String, Vec<SessionInfo>)> = grouped.into_iter().collect();
        ws_groups.sort_by(|a, b| {
            let a_pin = pinned_ws.contains(&a.0);
            let b_pin = pinned_ws.contains(&b.0);
            let a_cur = path_is_active_ws(active_ws.as_deref(), &a.0);
            let b_cur = path_is_active_ws(active_ws.as_deref(), &b.0);
            b_pin
                .cmp(&a_pin)
                .then_with(|| b_cur.cmp(&a_cur))
                .then_with(|| a.0.cmp(&b.0))
        });

        SidebarGroups {
            pinned_rows,
            all_sessions,
            ws_groups,
            active_ws,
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
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| s.clear_to_home(cx));
                        }
                        NavController::go_home(cx);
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

    /// 渲染侧栏固定导航入口（仅保留「自动化」与「插件」，上方「新建对话」位于 header）。
    pub(crate) fn render_sidebar_nav_strip(
        &self,
        active_route: NavRoute,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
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
            )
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

/// 判定给定路径是否为当前激活的工作区目录（支持符号链接等价比对）。
pub(crate) fn path_is_active_ws(active_ws: Option<&str>, ws_path: &str) -> bool {
    active_ws.is_some_and(|cur| {
        cur == ws_path
            || zhuye_desktop_host::workspace_state::same_path(
                std::path::Path::new(cur),
                std::path::Path::new(ws_path),
            )
    })
}
