//! 会话右上角胶囊及浮层内的「计划 / 目标」模式状态投影子模块。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, WeakEntity, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::sessions::PersistedGoalRecord;
use zhuye_protocol::{GoalState, GoalStatus};

use super::sections::{
    CapsuleSection, render_collapsible_section, set_capsule_open_with_prefs,
    toggle_capsule_from_trigger,
};
use crate::app::HostRuntime;
use crate::stores::types::AgentState;
use crate::stores::{AgentStoreHandle, DockTabKind};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::conversation::ChatView;
use crate::ui::conversation::chat_goal::{trigger_dismiss_goal, trigger_resume_goal};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::primitives::{
    pill_btn, status_dot, tr, tr_vars, with_running_capsule_glow, with_tooltip,
};

/// 判断当前会话是否处于「计划」模式或存在计划草案/成稿。
pub(super) fn is_plan_active(state: &AgentState) -> bool {
    state.permission_mode() == "plan"
        || state.plan().is_some()
        || state.plan_draft().is_some()
        || state.pending_plan().is_some()
}

/// 生成当前「计划」状态短标签（如 `计划 · 已就绪` / `计划 · 草稿` / `计划模式`）。
pub(super) fn plan_status_label(state: &AgentState, cx: &App) -> String {
    if state.pending_plan().is_some() || state.plan().is_some() {
        format!(
            "{} · {}",
            tr("statusPanel.plan", cx),
            tr("statusPanel.plan_ready", cx)
        )
    } else if state.plan_draft().is_some() {
        format!(
            "{} · {}",
            tr("statusPanel.plan", cx),
            tr("statusPanel.plan_draft", cx)
        )
    } else {
        tr("plan.title", cx)
    }
}

/// 判断当前会话是否处于「目标」模式（激活标志、存在 live 快照或存在可恢复断点）。
pub(super) fn is_goal_active(state: &AgentState, snapshot: Option<&GoalState>) -> bool {
    state.goal_active() || snapshot.is_some() || state.recoverable_goal().is_some()
}

/// 生成当前「目标」状态短标签（如 `目标 · 推进中` / `目标 · 受阻`）。
pub(super) fn goal_status_label(snapshot: Option<&GoalState>, cx: &App) -> String {
    let status_key = match snapshot.map(|s| s.status) {
        Some(GoalStatus::Paused) => "harness.corner.goal.status.paused",
        Some(GoalStatus::Blocked) => "harness.corner.goal.status.blocked",
        Some(GoalStatus::BudgetLimited) => "harness.corner.goal.status.budgetLimited",
        Some(GoalStatus::Complete) => "harness.corner.goal.status.complete",
        Some(GoalStatus::Active) | None => "harness.corner.goal.status.active",
    };
    format!("{} · {}", tr("statusPanel.goal", cx), tr(status_key, cx))
}

/// 按目标状态返回 `(bg, border, fg)` 主题色三元组。
pub(super) fn goal_tone_colors(
    snapshot: Option<&GoalState>,
    open: bool,
    t: &ZhuyeTheme,
) -> (Hsla, Hsla, Hsla) {
    match snapshot.map(|s| s.status) {
        Some(GoalStatus::Blocked | GoalStatus::BudgetLimited) => (t.warn_bg, t.warn, t.warn),
        Some(GoalStatus::Complete) => (t.ok_bg, t.ok, t.ok),
        Some(GoalStatus::Paused) => (if open { t.accent_bg } else { t.surface_2 }, t.line, t.fg_2),
        Some(GoalStatus::Active) | None => (
            if open { t.accent_soft } else { t.accent_bg },
            t.accent_line,
            t.accent,
        ),
    }
}

/// 渲染会话顶部右上角「目标」模式状态胶囊（运行中附带外圈柔光呼吸灯，点击展开右上角悬浮胶囊）。
pub(crate) fn render_chat_goal_capsule(
    state: &AgentState,
    snapshot: Option<&GoalState>,
    open: bool,
    t: &ZhuyeTheme,
    cx: &App,
    chat: WeakEntity<ChatView>,
) -> Option<AnyElement> {
    if !is_goal_active(state, snapshot) {
        return None;
    }
    let effective = snapshot.or_else(|| state.recoverable_goal().map(|r| &r.state));
    let (bg, border, fg) = goal_tone_colors(effective, open, t);
    let hover = t.accent_soft;
    let label = goal_status_label(effective, cx);
    let is_running = snapshot.map_or(state.goal_active(), |s| s.status == GoalStatus::Active);

    let pill = div()
        .id("chat-goal-capsule")
        .debug_selector(|| "chat-goal-capsule".into())
        .flex()
        .items_center()
        .gap(px(5.0))
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(t.fs_xs))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, window, cx| toggle_capsule_from_trigger(&chat, !open, window, cx))
        .child(if is_running {
            status_dot("chat-goal-capsule-dot", 5.5, fg, true)
        } else {
            Icon::new(IconName::CircleCheck)
                .size(px(12.0))
                .text_color(fg)
                .into_any_element()
        })
        .child(label);

    Some(with_running_capsule_glow(
        with_tooltip(pill, tr("nav.goals", cx)),
        "chat-goal-capsule-glow",
        fg,
        is_running,
    ))
}

/// 渲染悬浮胶囊展开面板内的「目标」可折叠状态分节。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_goal_popover_section(
    snapshot: Option<&GoalState>,
    recoverable: Option<&PersistedGoalRecord>,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let effective = snapshot.or_else(|| recoverable.map(|r| &r.state));
    let (bg, _, fg) = goal_tone_colors(effective, false, t);
    let label = goal_status_label(effective, cx);
    let summary = effective
        .map(|s| s.goal.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| tr("harness.corner.goal.noSnapshot", cx));
    let meta = effective.map(|s| {
        let turns = tr_vars(
            "harness.corner.goal.turns",
            &[("turns", s.turn_count.to_string())],
            cx,
        );
        let tokens = tr_vars(
            "harness.corner.goal.tokens",
            &[("tokens", s.tokens_used.to_string())],
            cx,
        );
        match s.token_budget {
            Some(budget) => format!(
                "{turns} · {tokens} / {}",
                tr_vars(
                    "harness.corner.goal.budgetShort",
                    &[("budget", budget.to_string())],
                    cx,
                )
            ),
            None => format!("{turns} · {tokens}"),
        }
    });
    let chat_open = chat.clone();
    let chat_exit = chat.clone();
    let chat_resume_cont = chat.clone();
    let chat_resume_only = chat.clone();
    let chat_dismiss = chat.clone();
    let rec_for_actions = recoverable.filter(|_| snapshot.is_none()).cloned();

    let action_row = if let Some(rec) = rec_for_actions {
        let st_cont = rec.state.clone();
        let st_only = rec.state.clone();
        let st_dismiss = rec.state;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                pill_btn(
                    "todo-pop-resume-goal-continue",
                    tr("chat.goalResume.resumeAndContinue", cx),
                    true,
                    t,
                )
                .on_click(move |_, _, cx| {
                    trigger_resume_goal(st_cont.clone(), true, cx);
                    set_capsule_open_with_prefs(&chat_resume_cont, false, cx);
                }),
            )
            .child(
                pill_btn(
                    "todo-pop-resume-goal-only",
                    tr("chat.goalResume.resumeOnly", cx),
                    false,
                    t,
                )
                .on_click(move |_, _, cx| {
                    trigger_resume_goal(st_only.clone(), false, cx);
                    set_capsule_open_with_prefs(&chat_resume_only, false, cx);
                }),
            )
            .child(
                pill_btn(
                    "todo-pop-dismiss-goal",
                    tr("chat.goalResume.dismiss", cx),
                    false,
                    t,
                )
                .on_click(move |_, _, cx| {
                    trigger_dismiss_goal(st_dismiss.clone(), cx);
                    set_capsule_open_with_prefs(&chat_dismiss, false, cx);
                }),
            )
    } else {
        let can_continue_mounted = cx.try_global::<AgentStoreHandle>().is_some_and(|h| {
            let st = h.0.read(cx).state();
            snapshot.is_some_and(|s| s.status == GoalStatus::Active)
                && !crate::stores::queue::select_is_turn_running(st)
                && !st.awaiting_continuation()
                && !crate::stores::queue::select_has_auto_wake_background_task(st)
        });
        let chat_cont = chat.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .when(can_continue_mounted, |row| {
                row.child(
                    pill_btn(
                        "todo-pop-continue-goal",
                        tr("harness.corner.goal.continue", cx),
                        true,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        crate::ui::conversation::chat_goal::trigger_continue_mounted_goal(cx);
                        set_capsule_open_with_prefs(&chat_cont, false, cx);
                    }),
                )
            })
            .child(
                pill_btn("todo-pop-open-goals", tr("nav.goals", cx), false, t).on_click(
                    move |_, _, cx| {
                        NavController::navigate(NavRoute::Goals, cx);
                        set_capsule_open_with_prefs(&chat_open, false, cx);
                    },
                ),
            )
            .child(
                pill_btn(
                    "todo-pop-exit-goal",
                    tr("harness.corner.goal.exit", cx),
                    false,
                    t,
                )
                .on_click(move |_, _, cx| {
                    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                        let host_for_exit = host.clone();
                        cx.spawn(async move |cx| {
                            let _ = host
                                .spawn_agent(|agent| async move {
                                    services::agent::exit_goal_mode(&agent).await
                                })
                                .await;
                            cx.update(|cx| {
                                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                    h.0.update(cx, |s, cx| {
                                        s.complete_goal_exit(&host_for_exit.agent, cx);
                                    });
                                }
                            });
                        })
                        .detach();
                    }
                    set_capsule_open_with_prefs(&chat_exit, false, cx);
                }),
            )
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .when_some(meta, |col, meta_txt| {
            col.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(meta_txt),
            )
        })
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(summary),
        )
        .child(action_row)
        .into_any_element();

    render_collapsible_section(
        CapsuleSection::Goal,
        "chat-pop-goal-section",
        "chat-pop-goal-toggle",
        tr("statusPanel.goal", cx),
        None,
        Some((label, bg, fg)),
        expanded,
        divider,
        chat,
        t,
        cx,
        body,
    )
}

/// 渲染悬浮胶囊展开面板内的「计划」可折叠状态分节（正文仍在右侧计划 Dock，此处展示状态与直达入口）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_plan_popover_section(
    state: &AgentState,
    expanded: bool,
    divider: bool,
    chat: WeakEntity<ChatView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let label = plan_status_label(state, cx);
    let plan_heading = state
        .plan()
        .map(|p| p.markdown.as_str())
        .or_else(|| state.plan_draft().map(|d| d.markdown.as_str()))
        .and_then(|md| {
            md.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.trim_start_matches('#').trim().to_string())
        })
        .unwrap_or_else(|| tr("plan.subtitle", cx));
    let chat_plan = chat.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(plan_heading),
        )
        .child(div().child(
            pill_btn("todo-pop-open-plan", tr("plan.bar.viewPlan", cx), false, t).on_click(
                move |_, _, cx| {
                    ShellActions::open_dock_tab(DockTabKind::Plan, cx);
                    set_capsule_open_with_prefs(&chat_plan, false, cx);
                },
            ),
        ))
        .into_any_element();

    render_collapsible_section(
        CapsuleSection::Plan,
        "chat-pop-plan-section",
        "chat-pop-plan-toggle",
        tr("statusPanel.plan", cx),
        None,
        Some((label, t.accent_bg, t.accent)),
        expanded,
        divider,
        chat,
        t,
        cx,
        body,
    )
}
