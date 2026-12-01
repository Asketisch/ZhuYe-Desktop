//! 侧栏会话聚合快照与顶部/快捷导航/底栏结构区块渲染。

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, px,
};
use zhuye_protocol::SessionInfo;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::TurnRunStatus;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_row::{PendingFlag, session_display_title};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{badge_pill, icon_btn, pill_btn, tr};

/// 侧栏渲染期会话过滤与按工作区分组后的快照数据。
pub(crate) struct SidebarGroups {
    pub(crate) pinned_rows: Vec<SessionInfo>,
    pub(crate) ws_groups: Vec<(String, Vec<SessionInfo>)>,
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

        let pinned_rows: Vec<SessionInfo> = top_sessions
            .iter()
            .filter(|s| pinned_set.contains(&s.session_id.to_string()))
            .cloned()
            .collect();

        let mut grouped: BTreeMap<String, Vec<SessionInfo>> = BTreeMap::new();
        for sess in top_sessions {
            let sid = sess.session_id.to_string();
            if pinned_set.contains(&sid) && query.is_empty() {
                continue;
            }
            let ws_key = sess
                .workspace
                .as_deref()
                .filter(|w| !w.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| tr("sidebar.group.noWorkspace", cx));
            grouped.entry(ws_key).or_default().push(sess);
        }

        let current_ws = cx
            .try_global::<HostRuntime>()
            .map(|rt| rt.agent.workspace().display().to_string())
            .unwrap_or_default();

        let mut ws_groups: Vec<(String, Vec<SessionInfo>)> = grouped.into_iter().collect();
        ws_groups.sort_by(|a, b| {
            let a_cur = a.0 == current_ws;
            let b_cur = b.0 == current_ws;
            b_cur.cmp(&a_cur).then_with(|| a.0.cmp(&b.0))
        });

        SidebarGroups {
            pinned_rows,
            ws_groups,
            children_map,
            running_ids,
            pending_flags,
        }
    }

    /// 渲染侧栏顶部（品牌标题 + 刷新 + 新建对话 + 搜索/待处理筛选）。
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
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(8.0)).h(px(8.0)).rounded(px(99.0)).bg(t.accent))
                            .child(
                                div()
                                    .text_size(px(t.fs_base))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("app.title", cx)),
                            ),
                    )
                    .child(
                        icon_btn("sb-refresh", IconName::RefreshCw, false, t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_sessions(cx))),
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
                        icon_btn(
                            "sb-pending-filter",
                            IconName::CircleAlert,
                            self.pending_only,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending_only = !this.pending_only;
                            cx.notify();
                        })),
                    ),
            )
    }

    /// 渲染侧栏固定快捷页面导航芯片条。
    pub(crate) fn render_sidebar_nav_strip(
        &self,
        active_route: NavRoute,
        t: &ZhuyeTheme,
        cx: &App,
    ) -> gpui_kit::Div {
        div()
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .flex_wrap()
            .gap(px(4.0))
            .border_b_1()
            .border_color(t.line)
            .child(
                nav_chip(
                    "sb-nav-auto",
                    tr("nav.automation", cx),
                    active_route == NavRoute::Automation,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Automation, cx)),
            )
            .child(
                nav_chip(
                    "sb-nav-market",
                    tr("nav.marketplace", cx),
                    active_route == NavRoute::Marketplace,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Marketplace, cx)),
            )
            .child(
                nav_chip(
                    "sb-nav-files",
                    tr("nav.files", cx),
                    active_route == NavRoute::Files,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Files, cx)),
            )
            .child(
                nav_chip(
                    "sb-nav-git",
                    tr("nav.git", cx),
                    active_route == NavRoute::Git,
                    t,
                )
                .on_click(|_, _, cx| NavController::navigate(NavRoute::Git, cx)),
            )
    }

    /// 渲染侧栏底部设置入口与当前版本号。
    pub(crate) fn render_sidebar_footer(&self, t: &ZhuyeTheme, cx: &App) -> gpui_kit::Div {
        let fill_hover = t.fill;
        div()
            .px(px(10.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(t.line)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("sb-settings")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_MD))
                    .cursor_pointer()
                    .hover(move |s| s.bg(fill_hover))
                    .on_click(|_, _, cx| NavController::navigate(NavRoute::Settings, cx))
                    .child(
                        Icon::new(IconName::Settings)
                            .size(px(14.0))
                            .text_color(t.fg_3),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_2)
                            .child(tr("nav.settings", cx)),
                    ),
            )
            .child(badge_pill(
                format!("v{}", env!("CARGO_PKG_VERSION")),
                t.fill,
                t.fg_4,
                t,
            ))
    }
}

fn nav_chip(
    id: &'static str,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .px(px(7.0))
        .py(px(2.5))
        .rounded(px(RADIUS_SM))
        .bg(if active { t.accent_soft } else { t.surface })
        .border_1()
        .border_color(if active { t.accent_line } else { t.line })
        .text_size(px(t.fs_xs))
        .text_color(if active { t.accent } else { t.fg_2 })
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}
