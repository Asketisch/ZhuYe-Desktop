//! 悬浮胶囊面板的「Subagents」与「交付物」可折叠分节渲染（自 `todo_capsule_sections.rs` 拆出守 ≤500 行预算）。

use std::collections::BTreeMap;

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, WeakEntity, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::event_msg::SubagentStatusSnapshot;

use super::sections::{CapsuleSection, render_collapsible_section, set_capsule_open_with_prefs};
use crate::stores::DockTabKind;
use crate::stores::types::AgentState;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::ChatView;
use crate::ui::conversation::activity::{TurnFileChange, derive_turn_changes};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::primitives::{badge_pill, pill_btn, subagent_state_badge, tr};

/// 渲染「Subagents」可折叠分节。
pub(super) fn render_subagents_section(
    state: &AgentState,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let list: &[SubagentStatusSnapshot] = state.subagents().last_status.as_deref().unwrap_or(&[]);
    if list.is_empty() && state.subagents().feed.is_empty() {
        return None;
    }
    let count = if !list.is_empty() {
        list.len()
    } else {
        state.subagents().feed.len()
    };
    let parent_sid = state.loaded_session_id().map(str::to_owned);
    let chat_all = chat.clone();
    let hover = t.fill;

    let body = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(list.iter().take(6).enumerate().map(|(idx, child)| {
            let cid = child.child_id.clone();
            let psid = parent_sid.clone();
            let chat_row = chat.clone();
            let label = if child.role.trim().is_empty() {
                cid.chars().take(8).collect::<String>()
            } else {
                child.role.clone()
            };
            let recent_feed: Vec<_> = state
                .subagents()
                .feed
                .iter()
                .rev()
                .filter(|entry| entry.child_id == cid)
                .take(2)
                .collect();
            div()
                .id(("chat-pop-sub-row", idx))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    if let Some(pid) = psid.clone() {
                        NavController::open_sub_session(pid, cid.clone(), cx);
                    } else {
                        ShellActions::open_dock_tab(DockTabKind::Agents, cx);
                    }
                    set_capsule_open_with_prefs(&chat_row, false, cx);
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .min_w(px(0.0))
                                .child(Icon::new(IconName::Bot).size(px(12.0)).text_color(t.accent))
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .overflow_hidden()
                                        .child(label),
                                ),
                        )
                        .child(subagent_state_badge(child.state, false, t, cx)),
                )
                .when(!recent_feed.is_empty(), |col| {
                    col.children(recent_feed.into_iter().rev().map(|entry| {
                        let color = if entry.is_error { t.danger } else { t.fg_3 };
                        div()
                            .pl(px(17.0))
                            .truncate()
                            .text_size(px(t.fs_xs - 1.0))
                            .text_color(color)
                            .child(entry.text.clone())
                    }))
                })
        }))
        .when(list.is_empty(), |col| {
            col.children(state.subagents().feed.iter().rev().take(4).map(|entry| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(Icon::new(IconName::Bot).size(px(12.0)).text_color(t.fg_3))
                    .child(format!("{}: {}", entry.role, entry.text))
            }))
        })
        .child(
            div().pt(px(2.0)).child(
                pill_btn(
                    "todo-pop-open-subagents",
                    tr("harness.corner.subagents.openAll", cx),
                    false,
                    t,
                )
                .on_click(move |_, _, cx| {
                    ShellActions::open_dock_tab(DockTabKind::Agents, cx);
                    set_capsule_open_with_prefs(&chat_all, false, cx);
                }),
            ),
        )
        .into_any_element();

    Some(render_collapsible_section(
        CapsuleSection::Subagents,
        "chat-pop-subagents-section",
        "chat-pop-subagents-toggle",
        tr("harness.corner.subagents.title", cx),
        None,
        Some((count.to_string(), t.fill, t.fg_2)),
        expanded,
        divider,
        chat,
        t,
        cx,
        body,
    ))
}

fn collect_session_file_changes(state: &AgentState) -> Vec<TurnFileChange> {
    let mut map: BTreeMap<String, TurnFileChange> = BTreeMap::new();
    for turn in state.turns() {
        for ch in derive_turn_changes(turn) {
            map.insert(ch.path.clone(), ch);
        }
    }
    map.into_values().collect()
}

/// 渲染「交付物」可折叠分节（展示当前计划文稿及本会话各轮产生的代码/文档改动列表）。
pub(super) fn render_deliverables_section(
    state: &AgentState,
    expanded: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    let changes = collect_session_file_changes(state);
    let plan_title = state
        .plan()
        .map(|p| p.markdown.as_str())
        .or_else(|| state.plan_draft().map(|d| d.markdown.as_str()))
        .map(|md| {
            md.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.trim_start_matches('#').trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| tr("plan.title", cx))
        });
    let total = changes.len() + usize::from(plan_title.is_some());
    if total == 0 {
        return None;
    }
    let chat_plan = chat.clone();
    let hover = t.fill;

    let body = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .when_some(plan_title, |col, title| {
            col.child(
                div()
                    .id("chat-pop-deliv-plan")
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |_, _, cx| {
                        ShellActions::open_dock_tab(DockTabKind::Plan, cx);
                        set_capsule_open_with_prefs(&chat_plan, false, cx);
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .min_w(px(0.0))
                            .child(
                                Icon::new(IconName::FileText)
                                    .size(px(12.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_2)
                                    .overflow_hidden()
                                    .child(title),
                            ),
                    )
                    .child(badge_pill(
                        tr("statusPanel.plan", cx),
                        t.accent_bg,
                        t.accent,
                        t,
                    )),
            )
        })
        .children(changes.into_iter().take(12).enumerate().map(|(idx, ch)| {
            let chat_file = chat.clone();
            let path = ch.path.clone();
            div()
                .id(("chat-pop-deliv-file", idx))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .px(px(6.0))
                .py(px(3.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| {
                    NavController::open_workspace_file(path.clone(), cx);
                    set_capsule_open_with_prefs(&chat_file, false, cx);
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .min_w(px(0.0))
                        .child(Icon::new(IconName::File).size(px(12.0)).text_color(t.fg_3))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_2)
                                .overflow_hidden()
                                .child(ch.path),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(t.fs_xs))
                        .child(
                            div()
                                .text_color(t.diff_add_fg)
                                .child(format!("+{}", ch.added)),
                        )
                        .child(
                            div()
                                .text_color(t.diff_del_fg)
                                .child(format!("−{}", ch.removed)),
                        ),
                )
        }))
        .into_any_element();

    Some(render_collapsible_section(
        CapsuleSection::Deliverables,
        "chat-pop-deliverables-section",
        "chat-pop-deliverables-toggle",
        tr("harness.corner.deliverables.title", cx),
        None,
        Some((total.to_string(), t.fill, t.fg_2)),
        expanded,
        false,
        chat,
        t,
        cx,
        body,
    ))
}
