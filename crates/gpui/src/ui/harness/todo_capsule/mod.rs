//! 会话顶部右上角 Todo / 目标 / 计划状态胶囊与右上角悬浮展开面板（兼供检查器概览复用）。

#[cfg(all(test, feature = "test-support"))]
mod todo_capsule_tests;

#[path = "todo_capsule_bg.rs"]
mod bg;
#[path = "todo_capsule_items.rs"]
mod items;
#[path = "todo_capsule_modes.rs"]
mod modes;
#[path = "todo_capsule_sections.rs"]
mod sections;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    StatefulInteractiveElement as _, Styled, WeakEntity, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::GoalState;
use zhuye_protocol::event_msg::PlanStepStatus;

use self::bg::render_background_popover_section;
pub(crate) use self::bg::render_chat_bg_capsule;
use self::items::{render_deliverables_section, render_subagents_section};
pub(crate) use self::modes::render_chat_goal_capsule;
use self::modes::{
    goal_status_label, goal_tone_colors, is_goal_active, is_plan_active, plan_status_label,
    render_goal_popover_section, render_plan_popover_section,
};
pub(crate) use self::sections::{
    CapsuleEnvMeta, CapsulePanelState, apply_capsule_open, collect_workspace_git_meta_async,
    render_capsule_toggle_btn, set_capsule_open_with_prefs, spawn_git_meta_refresh,
    toggle_capsule_from_trigger,
};
use self::sections::{CapsuleSection, render_collapsible_section, render_env_section};
use crate::stores::DockTabKind;
use crate::stores::aux_types::is_background_task_active;
use crate::stores::types::{AgentState, TodoItemStatus};
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{
    badge_pill, icon_btn_tip, pill_btn, status_dot, tr, tr_vars, with_running_capsule_glow,
    with_tooltip,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TodoBadgeKind {
    Done,
    Active,
    Pending,
    Skipped,
}

fn collect_todo_entries(state: &AgentState) -> Vec<(String, TodoBadgeKind, Option<String>)> {
    if !state.todos().is_empty() {
        return state
            .todos()
            .iter()
            .map(|td| {
                let kind = match td.status {
                    TodoItemStatus::Completed => TodoBadgeKind::Done,
                    TodoItemStatus::InProgress => TodoBadgeKind::Active,
                    TodoItemStatus::Pending => TodoBadgeKind::Pending,
                };
                (td.content.clone(), kind, td.active_form.clone())
            })
            .collect();
    }
    state
        .plan_steps()
        .iter()
        .map(|st| {
            let kind = match st.status {
                PlanStepStatus::Done => TodoBadgeKind::Done,
                PlanStepStatus::InProgress => TodoBadgeKind::Active,
                PlanStepStatus::Skipped => TodoBadgeKind::Skipped,
                PlanStepStatus::Pending => TodoBadgeKind::Pending,
            };
            (st.title.clone(), kind, None)
        })
        .collect()
}

/// 渲染结构化待办条列表（进行中项就地高亮，不重复堆叠相同首行；供胶囊浮层与检查器共同消费）。
pub(crate) fn render_todo_items_list(state: &AgentState, t: &ZhuyeTheme) -> Option<gpui_kit::Div> {
    let entries = collect_todo_entries(state);
    if entries.is_empty() {
        return None;
    }

    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(entries.into_iter().map(|(label, kind, active_form)| {
                let is_active = kind == TodoBadgeKind::Active;
                let text = if is_active {
                    active_form.unwrap_or(label)
                } else {
                    label
                };
                let (mark, mark_fg, text_fg) = match kind {
                    TodoBadgeKind::Done => ("✓", t.ok, t.fg_3),
                    TodoBadgeKind::Active => ("●", t.accent, t.fg),
                    TodoBadgeKind::Skipped => ("−", t.fg_4, t.fg_4),
                    TodoBadgeKind::Pending => ("○", t.fg_3, t.fg_2),
                };
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.0))
                    .text_size(px(t.fs_xs))
                    .when(is_active, |row| {
                        row.px(px(7.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.accent_bg)
                            .border_1()
                            .border_color(t.accent_line)
                    })
                    .child(div().flex_shrink_0().text_color(mark_fg).child(mark))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_color(text_fg)
                            .child(text),
                    )
            })),
    )
}

/// 渲染会话顶部右上角 `Todo done/total` 胶囊按钮（点击在会话右上展开悬浮状态胶囊面板）。
pub(crate) fn render_chat_todo_capsule(
    state: &AgentState,
    open: bool,
    running: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> Option<AnyElement> {
    let entries = collect_todo_entries(state);
    if entries.is_empty() {
        return None;
    }
    let total = entries.len();
    let done = entries
        .iter()
        .filter(|(_, k, _)| *k == TodoBadgeKind::Done)
        .count();
    let has_active = entries.iter().any(|(_, k, _)| *k == TodoBadgeKind::Active);
    let animate = has_active && running;
    let hover = if open { t.accent_soft } else { t.fill };
    let border = if open || has_active {
        t.accent_line
    } else {
        t.line
    };
    let fg = if open || has_active {
        t.accent
    } else if done == total {
        t.ok
    } else {
        t.fg_2
    };

    let pill = div()
        .id("chat-todo-capsule")
        .debug_selector(|| "chat-todo-capsule".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(if open { t.accent_bg } else { t.surface_2 })
        .border_1()
        .border_color(border)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| toggle_capsule_from_trigger(&chat, !open, window, cx))
        .child(if has_active {
            status_dot("chat-todo-capsule-dot", 5.5, t.accent, animate)
        } else {
            Icon::new(IconName::Check)
                .size(px(12.0))
                .text_color(fg)
                .into_any_element()
        })
        .child(format!("Todo {done}/{total}"));

    Some(with_running_capsule_glow(
        with_tooltip(pill, tr("inspector.todoList", cx)),
        "chat-todo-capsule-glow",
        t.accent,
        animate,
    ))
}

/// 渲染点击胶囊或「工作区面板」按钮后锚定在会话右上角（`.absolute().top(44px).right(16px)`）的悬浮状态面板；
/// 支持按分节独立折叠/展开、一键全部折叠/展开，以及点按按钮或 Esc 彻底收起隐藏。
pub(crate) fn render_chat_capsule_overlay(
    view: &ChatView,
    state: &AgentState,
    goal_snapshot: Option<&GoalState>,
    t: &ZhuyeTheme,
    cx: &gpui_kit::Context<ChatView>,
) -> Option<AnyElement> {
    let env_meta = CapsuleEnvMeta {
        branch: view.git_branch.as_deref(),
        git_summary: view.git_summary,
        tokens: state.tokens(),
        context_window_size: state.context_window_size(),
    };
    render_chat_todo_popover(
        state,
        goal_snapshot,
        env_meta,
        &view.capsule_sections,
        view.todo_pop_open,
        t,
        cx,
        cx.entity().downgrade(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_chat_todo_popover(
    state: &AgentState,
    goal_snapshot: Option<&GoalState>,
    env_meta: CapsuleEnvMeta<'_>,
    sections_state: &CapsulePanelState,
    open: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> Option<AnyElement> {
    if !open {
        return None;
    }
    let todo_body = render_todo_items_list(state, t);
    let has_plan = is_plan_active(state);
    let has_goal = is_goal_active(state, goal_snapshot);
    let recoverable_goal = (!state.goal_active() && goal_snapshot.is_none())
        .then(|| state.recoverable_goal())
        .flatten();
    let effective_goal = goal_snapshot.or_else(|| recoverable_goal.map(|r| &r.state));

    let entries = collect_todo_entries(state);
    let total = entries.len();
    let done = entries
        .iter()
        .filter(|(_, k, _)| *k == TodoBadgeKind::Done)
        .count();

    let deliv_el =
        render_deliverables_section(state, sections_state.deliverables_open, chat.clone(), t, cx);
    let subagents_el = render_subagents_section(
        state,
        sections_state.subagents_open,
        deliv_el.is_some(),
        chat.clone(),
        t,
        cx,
    );
    let bg_after = subagents_el.is_some() || deliv_el.is_some();
    let bg_el = render_background_popover_section(
        state,
        sections_state.background_open,
        bg_after,
        chat.clone(),
        t,
        cx,
    );
    let todo_after = bg_el.is_some() || bg_after;
    let plan_after = todo_body.is_some() || todo_after;
    let goal_after = has_plan || plan_after;
    let env_after = has_goal || goal_after;
    let any_section_open = sections_state.any_open();
    let active_bg = state
        .background_tasks()
        .iter()
        .filter(|b| is_background_task_active(b.status))
        .count();

    let chat_inspector = chat.clone();
    let chat_collapse_all = chat.clone();
    let chat_hide = chat.clone();
    let chat_env = chat.clone();
    let chat_goal = chat.clone();
    let chat_plan = chat.clone();

    Some(
        div()
            .id("chat-todo-popover")
            .debug_selector(|| "chat-todo-popover".into())
            .absolute()
            .top(px(44.0))
            .right(px(16.0))
            .w(px(336.0))
            .max_h(px(460.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.line_2)
            .shadow_md()
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(5.0))
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("harness.corner.panelTitle", cx)),
                            )
                            .when(total > 0, |row| {
                                row.child(badge_pill(format!("{done}/{total}"), t.fill, t.fg_2, t))
                            })
                            .when(has_goal, |row| {
                                let (g_bg, _, g_fg) = goal_tone_colors(effective_goal, false, t);
                                row.child(badge_pill(
                                    goal_status_label(effective_goal, cx),
                                    g_bg,
                                    g_fg,
                                    t,
                                ))
                            })
                            .when(has_plan, |row| {
                                row.child(badge_pill(
                                    plan_status_label(state, cx),
                                    t.accent_bg,
                                    t.accent,
                                    t,
                                ))
                            })
                            .when(active_bg > 0, |row| {
                                row.child(badge_pill(
                                    tr_vars(
                                        "bgTask.capsuleRunning",
                                        &[("active", active_bg.to_string())],
                                        cx,
                                    ),
                                    t.accent_bg,
                                    t.accent,
                                    t,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                pill_btn("todo-pop-inspector", tr("inspector.title", cx), false, t)
                                    .on_click(move |_, _, cx| {
                                        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
                                        set_capsule_open_with_prefs(&chat_inspector, false, cx);
                                    }),
                            )
                            .child(
                                icon_btn_tip(
                                    "chat-pop-collapse-all",
                                    IconName::ChevronsUpDown,
                                    !any_section_open,
                                    tr(
                                        if any_section_open {
                                            "harness.corner.collapseAll"
                                        } else {
                                            "harness.corner.expandAll"
                                        },
                                        cx,
                                    ),
                                    t,
                                )
                                .on_click(move |_, _, cx| {
                                    let _ = chat_collapse_all.update(cx, |this, cx| {
                                        let next = !this.capsule_sections.any_open();
                                        this.capsule_sections.set_all(next);
                                        cx.notify();
                                    });
                                }),
                            )
                            .child(
                                icon_btn_tip(
                                    "chat-pop-hide",
                                    IconName::EyeOff,
                                    false,
                                    tr("harness.corner.hidePanel", cx),
                                    t,
                                )
                                .on_click(move |_, _, cx| {
                                    set_capsule_open_with_prefs(&chat_hide, false, cx);
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chat-todo-popover-scroll")
                    .w_full()
                    .max_h(px(390.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(render_env_section(
                        env_meta,
                        sections_state.env_open,
                        env_after,
                        chat_env,
                        t,
                        cx,
                    ))
                    .when(has_goal, |scroll| {
                        scroll.child(render_goal_popover_section(
                            goal_snapshot,
                            recoverable_goal,
                            sections_state.goal_open,
                            goal_after,
                            chat_goal,
                            t,
                            cx,
                        ))
                    })
                    .when(has_plan, |scroll| {
                        scroll.child(render_plan_popover_section(
                            state,
                            sections_state.plan_open,
                            plan_after,
                            chat_plan,
                            t,
                            cx,
                        ))
                    })
                    .when_some(todo_body, |scroll, body| {
                        scroll.child(render_collapsible_section(
                            CapsuleSection::Todo,
                            "chat-pop-todo-section",
                            "chat-pop-todo-toggle",
                            tr("harness.corner.progress.title", cx),
                            None,
                            Some((format!("{done}/{total}"), t.fill, t.fg_2)),
                            sections_state.todo_open,
                            todo_after,
                            chat,
                            t,
                            cx,
                            body.into_any_element(),
                        ))
                    })
                    .when_some(bg_el, |scroll, bg| scroll.child(bg))
                    .when_some(subagents_el, |scroll, sub| scroll.child(sub))
                    .when_some(deliv_el, |scroll, deliv| scroll.child(deliv)),
            )
            .into_any_element(),
    )
}
