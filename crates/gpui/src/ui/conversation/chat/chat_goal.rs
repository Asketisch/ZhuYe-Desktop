//! `ChatView` 与工作区胶囊 / Goals 页签共享的 Goal 断点恢复、继续与放弃组件与动作。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::sessions::PersistedGoalRecord;
use zhuye_protocol::{GoalState, GoalStatus};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

/// 计算未挂载但可恢复 Goal 断点的轻量指纹（供 `ChatChromeKey` 变更感知）。
pub(crate) fn goal_resume_card_key(rec: Option<&PersistedGoalRecord>) -> Option<String> {
    rec.map(|r| {
        format!(
            "{}:{}:{}",
            r.state.goal,
            r.stop_code.as_deref().unwrap_or(""),
            r.state.turn_count
        )
    })
}

/// 恢复未完成的 Goal 状态，并按需同步投递一条继续执行回合以接续推进目标。
pub(crate) fn trigger_resume_goal(state: GoalState, also_continue: bool, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    let continue_prompt = also_continue.then(|| tr("chat.goalResume.continuePrompt", cx));
    cx.spawn(async move |cx| {
        let host_for_agent = host.clone();
        let res = host
            .spawn_agent(|agent| async move {
                services::agent::resume_goal(&agent, state)
                    .await
                    .map_err(|e| e.msg)
            })
            .await;
        cx.update(|cx| match res {
            Ok(Ok(_)) => {
                let agent = host_for_agent.agent.clone();
                store_h.0.update(cx, |s, cx| {
                    s.refresh_goal_from_host(&agent, cx);
                    s.set_goal_active(true, false, cx);
                    if let Some(prompt) = continue_prompt {
                        s.continue_mounted_goal(prompt, agent, cx);
                    }
                });
                ToastDispatch::info(cx, tr("chat.goalResume.resumedToast", cx));
            }
            Ok(Err(msg)) => ToastDispatch::error(cx, msg),
            Err(e) => ToastDispatch::error(cx, e.to_string()),
        });
    })
    .detach();
}

/// 向已挂载但处于空闲/暂停态的 Goal 立即发送继续执行提示（绕过等待期自动入队）。
pub(crate) fn trigger_continue_mounted_goal(cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    let prompt = tr("chat.goalResume.continuePrompt", cx);
    let agent = host.agent.clone();
    store_h.0.update(cx, |s, cx| {
        s.continue_mounted_goal(prompt, agent, cx);
    });
}

/// 显式放弃当前会话可恢复的 Goal 断点，写回 `resumable = false`、隐藏引导横幅并尝试排空队列。
pub(crate) fn trigger_dismiss_goal(fallback: GoalState, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    let sid = host.agent.bound_session_id().or_else(|| {
        store_h
            .0
            .read(cx)
            .state()
            .loaded_session_id()
            .and_then(|s| zhuye_protocol::ThreadId::parse_str(s).ok())
    });
    let agent = host.agent.clone();
    store_h.0.update(cx, |s, cx| {
        s.clear_recoverable_goal_and_drain(&agent, cx);
    });
    let Some(sid) = sid else {
        return;
    };
    cx.spawn(async move |cx| {
        let res = host
            .spawn_agent(|agent| async move {
                services::agent::dismiss_recoverable_goal(&agent, sid, Some(fallback))
                    .await
                    .map_err(|e| e.msg)
            })
            .await;
        cx.update(|cx| match res {
            Ok(Ok(())) => ToastDispatch::info(cx, tr("chat.goalResume.dismissedToast", cx)),
            Ok(Err(msg)) => ToastDispatch::error(cx, msg),
            Err(e) => ToastDispatch::error(cx, e.to_string()),
        });
    })
    .detach();
}

/// 生成供 Goal 恢复横幅与 `GoalsPageView` 卡片共用的停止原因/进度说明行。
pub(crate) fn goal_resume_meta_line(rec: &PersistedGoalRecord, cx: &App) -> String {
    if rec.stop_code.as_deref() == Some("legacy_interrupted") {
        return tr("chat.goalResume.legacyHint", cx);
    }
    let meta = tr_vars(
        "chat.goalResume.meta",
        &[
            ("turns", rec.state.turn_count.to_string()),
            ("tokens", rec.state.tokens_used.to_string()),
        ],
        cx,
    );
    match rec
        .stop_reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(reason) => format!(
            "{meta} · {}",
            tr_vars(
                "chat.goalResume.stopReason",
                &[("reason", reason.to_string())],
                cx
            )
        ),
        None => meta,
    }
}

/// 在聊天页输入框上方渲染可一键恢复的 Goal 断点横幅。
pub(crate) fn render_goal_resume_banner(
    rec: &PersistedGoalRecord,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let status_key = match rec.state.status {
        GoalStatus::Blocked => "harness.corner.goal.status.blocked",
        GoalStatus::BudgetLimited => "harness.corner.goal.status.budgetLimited",
        GoalStatus::Complete => "harness.corner.goal.status.complete",
        GoalStatus::Paused | GoalStatus::Active => "harness.corner.goal.status.paused",
    };
    let is_warn = matches!(
        rec.state.status,
        GoalStatus::Blocked | GoalStatus::BudgetLimited
    ) || rec
        .stop_code
        .as_deref()
        .is_some_and(|c| c.contains("ERROR") || c.starts_with("GOAL_"));
    let (badge_bg, border_color, badge_fg) = if is_warn {
        (t.warn_bg, t.warn, t.warn)
    } else {
        (t.accent_bg, t.accent_line, t.accent)
    };
    let meta_line = goal_resume_meta_line(rec, cx);
    let st_continue = rec.state.clone();
    let st_only = rec.state.clone();
    let st_dismiss = rec.state.clone();

    div()
        .w_full()
        .flex()
        .justify_center()
        .px(px(16.0))
        .pb(px(6.0))
        .child(
            div()
                .id("chat-goal-resume-banner")
                .debug_selector(|| "chat-goal-resume-banner".into())
                .w_full()
                .max_w(px(780.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(border_color)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    Icon::new(IconName::CircleCheck)
                                        .size(px(13.0))
                                        .text_color(badge_fg),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("chat.goalResume.title", cx)),
                                )
                                .child(badge_pill(tr(status_key, cx), badge_bg, badge_fg, t)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_2)
                                .line_clamp(2)
                                .child(rec.state.goal.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(meta_line),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_btn(
                                "chat-goal-resume-continue",
                                tr("chat.goalResume.resumeAndContinue", cx),
                                true,
                                t,
                            )
                            .on_click(move |_, _, cx| {
                                trigger_resume_goal(st_continue.clone(), true, cx);
                            }),
                        )
                        .child(
                            pill_btn(
                                "chat-goal-resume-only",
                                tr("chat.goalResume.resumeOnly", cx),
                                false,
                                t,
                            )
                            .on_click(move |_, _, cx| {
                                trigger_resume_goal(st_only.clone(), false, cx);
                            }),
                        )
                        .child(
                            pill_btn(
                                "chat-goal-dismiss",
                                tr("chat.goalResume.dismiss", cx),
                                false,
                                t,
                            )
                            .on_click(move |_, _, cx| {
                                trigger_dismiss_goal(st_dismiss.clone(), cx);
                            }),
                        ),
                ),
        )
        .into_any_element()
}

/// 渲染跨模型组 Failover（持久化切组或单次 `SpecFallback` 临时回退）顶部提示横幅。
pub(crate) fn render_plan_failover_banner(
    banner: &crate::stores::types::PlanFailoverBanner,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let key = if banner.temporary {
        "failover.temporaryBanner"
    } else {
        "failover.switchedBanner"
    };
    let text = tr_vars(
        key,
        &[("from", banner.from.clone()), ("to", banner.to.clone())],
        cx,
    );
    div()
        .id("chat-failover-banner")
        .mx(px(16.0))
        .mt(px(8.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(crate::theme::tokens::RADIUS_SM))
        .bg(t.warn_bg)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(t.fs_xs))
                .text_color(t.warn)
                .child(text),
        )
        .child(
            pill_btn(
                "chat-failover-dismiss",
                tr("failover.dismiss", cx),
                false,
                t,
            )
            .on_click(|_, _, cx| {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| s.dismiss_plan_failover(cx));
                }
            }),
        )
        .into_any_element()
}
