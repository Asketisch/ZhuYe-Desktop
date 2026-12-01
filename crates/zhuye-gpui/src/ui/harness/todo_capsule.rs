//! 会话顶部右上角 Todo 进度胶囊与展开列表（兼供检查器概览复用）。

use gpui_kit::component::Icon;
use gpui_kit::component::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, WeakEntity, div, px,
};
use zhuye_protocol::event_msg::PlanStepStatus;

use crate::stores::DockTabKind;
use crate::stores::types::{AgentState, TodoItemStatus};
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, pill_btn, tr, with_tooltip};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TodoBadgeKind {
    Done,
    Active,
    Pending,
    Skipped,
}

fn collect_todo_entries(state: &AgentState) -> Vec<(String, TodoBadgeKind, Option<String>)> {
    if !state.todos.is_empty() {
        return state
            .todos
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
        .plan_steps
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

/// 渲染结构化待办条列表（供会话右上角胶囊弹层与右侧检查器共同消费）。
pub(crate) fn render_todo_items_list(state: &AgentState, t: &ZhuyeTheme) -> Option<gpui_kit::Div> {
    let entries = collect_todo_entries(state);
    if entries.is_empty() {
        return None;
    }
    let active_banner = entries
        .iter()
        .find(|(_, k, _)| *k == TodoBadgeKind::Active)
        .map(|(text, _, form)| form.as_deref().unwrap_or(text).to_string());

    let mut col = div().flex().flex_col().gap(px(5.0));
    if let Some(active) = active_banner {
        col = col.child(
            div()
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_MD))
                .bg(t.accent_bg)
                .border_1()
                .border_color(t.accent_line)
                .text_size(px(t.fs_xs))
                .text_color(t.accent)
                .child(format!("● {active}")),
        );
    }
    Some(col.children(entries.into_iter().map(|(label, kind, _)| {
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
            .child(div().flex_shrink_0().text_color(mark_fg).child(mark))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_color(text_fg)
                    .child(label),
            )
    })))
}

/// 渲染会话顶部右上角 `Todo done/total` 胶囊按钮（与计划胶囊并排展示）。
pub(crate) fn render_chat_todo_capsule(
    state: &AgentState,
    open: bool,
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

    Some(
        with_tooltip(
            div()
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
                .on_click(move |_, _, cx| {
                    let _ = chat.update(cx, |this, cx| {
                        this.todo_pop_open = !this.todo_pop_open;
                        cx.notify();
                    });
                })
                .child(Icon::new(IconName::Check).size(px(12.0)).text_color(fg))
                .child(format!("Todo {done}/{total}")),
            tr("inspector.todoList", cx),
        )
        .into_any_element(),
    )
}

/// 渲染点击 `Todo` 胶囊后在会话右上展开的待办明细浮层。
pub(crate) fn render_chat_todo_popover(
    state: &AgentState,
    open: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> Option<AnyElement> {
    if !open {
        return None;
    }
    let body = render_todo_items_list(state, t)?;
    let entries = collect_todo_entries(state);
    let total = entries.len();
    let done = entries
        .iter()
        .filter(|(_, k, _)| *k == TodoBadgeKind::Done)
        .count();

    Some(
        div()
            .id("chat-todo-popover")
            .debug_selector(|| "chat-todo-popover".into())
            .absolute()
            .top(px(40.0))
            .right(px(16.0))
            .w(px(320.0))
            .max_h(px(340.0))
            .overflow_y_scrollbar()
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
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
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("inspector.todoList", cx)),
                            )
                            .child(badge_pill(format!("{done}/{total}"), t.fill, t.fg_2, t)),
                    )
                    .child(
                        pill_btn("todo-pop-inspector", tr("inspector.title", cx), false, t)
                            .on_click(move |_, _, cx| {
                                ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
                                let _ = chat.update(cx, |this, cx| {
                                    this.todo_pop_open = false;
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .child(body)
            .into_any_element(),
    )
}
