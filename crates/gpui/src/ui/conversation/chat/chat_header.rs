//! 主聊天区域顶部标题栏、子代理只读查看横幅与右侧 Diff 分屏面板子视图。

use gpui_kit::component::IconName;
use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::GoalState;

use crate::app::HostRuntime;
use crate::stores::PreferencesStore;
use crate::stores::aux_types::is_background_task_active;
use crate::stores::types::AgentState;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::conversation::chat_view::ChatView;
use crate::ui::conversation::message_list::MessageListView;
use crate::ui::harness::plan_dock::render_chat_plan_capsule;
use crate::ui::harness::todo_capsule::{
    render_capsule_toggle_btn, render_chat_bg_capsule, render_chat_goal_capsule,
    render_chat_todo_capsule,
};
use crate::ui::nav::{ChatViewMode, NavController};
use crate::ui::primitives::{icon_btn_tip, pill_btn, status_dot, tr, tr_vars};
use crate::widgets::code_diff::DiffViewerView;

/// 主聊天顶栏渲染上下文。
pub(crate) struct ChatHeaderOpts<'a> {
    pub state: &'a AgentState,
    pub goal_snapshot: Option<&'a GoalState>,
    pub view_mode: ChatViewMode,
    pub running: bool,
    pub split_on: bool,
    pub theme: &'a ZhuyeTheme,
}

/// 渲染主聊天顶栏（运行态指示、标题、Git 变更、状态胶囊与视图切换簇）。
pub(crate) fn render_chat_header(
    chat: &ChatView,
    opts: ChatHeaderOpts<'_>,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let t = opts.theme;
    let title = opts
        .state
        .loaded_session_id()
        .map(|id| {
            tr_vars(
                "chat.sessionTitle",
                &[("id", id.chars().take(8).collect::<String>())],
                cx,
            )
        })
        .unwrap_or_else(|| tr("nav.newChat", cx));

    div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(16.0))
        .py(px(7.0))
        .border_b_1()
        .border_color(t.line)
        .bg(t.bg)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(opts.running, |row| {
                    row.child(status_dot("chat-head-running-dot", 6.0, t.accent, true))
                })
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .child(title),
                )
                .when_some(chat.render_remote_header_badge(t, cx), |row, b| {
                    row.child(b)
                })
                .when_some(chat.git_summary, |row, (a, d)| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(px(t.fs_xs))
                            .child(div().text_color(t.diff_add_fg).child(format!("+{a}")))
                            .child(div().text_color(t.diff_del_fg).child(format!("−{d}"))),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .children(render_chat_bg_capsule(
                    opts.state,
                    chat.todo_pop_open,
                    chat.capsule_sections.background_open,
                    t,
                    cx,
                    cx.entity().downgrade(),
                ))
                .children(render_chat_todo_capsule(
                    opts.state,
                    chat.todo_pop_open,
                    opts.running,
                    t,
                    cx,
                    cx.entity().downgrade(),
                ))
                .children(render_chat_goal_capsule(
                    opts.state,
                    opts.goal_snapshot,
                    chat.todo_pop_open,
                    t,
                    cx,
                    cx.entity().downgrade(),
                ))
                .children(render_chat_plan_capsule(opts.state, opts.running, t, cx))
                .child(
                    pill_btn(
                        "viewring-chat",
                        tr("view.chat", cx),
                        opts.view_mode == ChatViewMode::Chat,
                        t,
                    )
                    .on_click(|_, _, cx| NavController::set_view_mode(ChatViewMode::Chat, cx)),
                )
                .child(
                    pill_btn(
                        "viewring-traj",
                        tr("view.traj", cx),
                        opts.view_mode == ChatViewMode::Trajectory,
                        t,
                    )
                    .on_click(|_, _, cx| {
                        NavController::set_view_mode(ChatViewMode::Trajectory, cx)
                    }),
                )
                .when(chat.bound_session_id.is_some(), |row| {
                    row.child(
                        pill_btn("head-fork", tr("head.fork", cx), false, t)
                            .on_click(cx.listener(|this, _, _, cx| this.fork_active(None, cx))),
                    )
                })
                .child(
                    icon_btn_tip(
                        "head-split",
                        IconName::LayoutDashboard,
                        opts.split_on,
                        tr("chat.toggleSplit", cx),
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = cx.try_global::<PreferencesStore>() {
                            p.update(|d| d.ui_prefs.chat_diff_split = !d.ui_prefs.chat_diff_split);
                        }
                        this.refresh_split_diff(cx);
                        cx.notify();
                    })),
                )
                .child(render_capsule_toggle_btn(
                    chat.todo_pop_open,
                    opts.running
                        || opts
                            .state
                            .background_tasks()
                            .iter()
                            .any(|b| is_background_task_active(b.status)),
                    t,
                    cx,
                    cx.entity().downgrade(),
                )),
        )
        .into_any_element()
}

/// 渲染子代理只读回放查看区域。
pub(crate) fn render_subagent_view(
    child_id: String,
    sub_messages: Entity<MessageListView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(6.0))
                .bg(t.accent_bg)
                .border_b_1()
                .border_color(t.accent_line)
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.accent)
                        .child(tr_vars("chat.subagentBanner", &[("id", child_id)], cx)),
                )
                .child(
                    pill_btn("sub-back", tr("chat.backToParent", cx), false, t)
                        .on_click(|_, _, cx| NavController::close_sub_session(cx)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(sub_messages),
        )
        .into_any_element()
}

/// 渲染右侧分屏 Diff 面板。
pub(crate) fn render_split_diff_panel(
    diff_viewer: Entity<DiffViewerView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    div()
        .w(px(380.0))
        .h_full()
        .border_l_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg_3)
                .child(tr("chat.diffHeader", cx)),
        )
        .child(div().flex_1().overflow_hidden().child(diff_viewer))
        .into_any_element()
}

/// 渲染主聊天区顶部上下文接近上限警告条与快速压缩按钮。
pub(crate) fn render_context_warn_banner(pct: u32, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    div()
        .mx(px(16.0))
        .mt(px(8.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(crate::theme::tokens::RADIUS_SM))
        .bg(t.warn_bg)
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_size(px(t.fs_xs)).text_color(t.warn).child(
            crate::ui::primitives::tr_vars("chat.contextWarn", &[("pct", pct.to_string())], cx),
        ))
        .child(
            pill_btn("ctx-compact", tr("chat.compactBtn", cx), false, t).on_click(|_, _, cx| {
                if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                    cx.spawn(async move |_| {
                        let _ = host
                            .spawn_agent(|agent| async move {
                                services::agent::compact(&agent, None).await
                            })
                            .await;
                    })
                    .detach();
                }
            }),
        )
        .into_any_element()
}
