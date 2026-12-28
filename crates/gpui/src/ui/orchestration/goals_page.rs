//! 目标模式（Goals Mode）监控与进入/退出控制视图（`NavRoute::Goals`）。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::GoalVerdict;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::conversation::chat_goal::{
    goal_resume_meta_line, trigger_dismiss_goal, trigger_resume_goal,
};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, theme, tr, tr_vars};

/// Goals 控制与轮次校验记录页。
pub struct GoalsPageView {
    pub(crate) goal_in: Entity<InputState>,
    pub(crate) verify_in: Entity<InputState>,
    pub(crate) budget_in: Entity<InputState>,
}

impl GoalsPageView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_goal = tr("goals.phDesc", cx);
        let ph_cmd = tr("goals.phCmd", cx);
        let ph_budget = tr("goals.phBudget", cx);
        let goal_in = cx.new(|cx| InputState::new(window, cx).placeholder(ph_goal));
        let verify_in = cx.new(|cx| InputState::new(window, cx).placeholder(ph_cmd));
        let budget_in = cx.new(|cx| InputState::new(window, cx).placeholder(ph_budget));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph_goal = tr("goals.phDesc", cx);
            let ph_cmd = tr("goals.phCmd", cx);
            let ph_budget = tr("goals.phBudget", cx);
            this.goal_in
                .update(cx, |st, cx| st.set_placeholder(ph_goal, window, cx));
            this.verify_in
                .update(cx, |st, cx| st.set_placeholder(ph_cmd, window, cx));
            this.budget_in
                .update(cx, |st, cx| st.set_placeholder(ph_budget, window, cx));
            cx.notify();
        })
        .detach();
        Self {
            goal_in,
            verify_in,
            budget_in,
        }
    }

    fn start_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let goal = self.goal_in.read(cx).value().trim().to_string();
        if goal.is_empty() {
            let msg = tr("goals.descRequired", cx);
            ToastDispatch::warn(cx, msg);
            return;
        }
        let verify = {
            let v = self.verify_in.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let budget = self.budget_in.read(cx).value().trim().parse::<u64>().ok();
        self.goal_in.update(cx, |s, cx| s.set_value("", window, cx));
        cx.spawn(async move |_, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::agent::enter_goal_mode(&agent, goal, verify, budget).await
                })
                .await;
            cx.update(|cx| match res {
                Ok(Ok(_)) => {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            s.set_goal_active(true, false, cx);
                        });
                    }
                    ToastDispatch::info(cx, tr("goals.enteredToast", cx));
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    fn exit_goal(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let host_for_exit = host.clone();
        cx.spawn(async move |_, cx| {
            let res = host
                .spawn_agent(|agent| async move { services::agent::exit_goal_mode(&agent).await })
                .await;
            cx.update(|cx| {
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        s.complete_goal_exit(&host_for_exit.agent, cx);
                    });
                }
                if let Ok(Err(e)) = res {
                    ToastDispatch::error(cx, e.msg);
                }
            });
        })
        .detach();
    }
}

impl Render for GoalsPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let (goal_active, snapshot, recoverable) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = h.0.read(cx);
                let live = cx
                    .try_global::<HostRuntime>()
                    .and_then(|rt| services::agent::goal_snapshot(&rt.agent));
                let snap = live.or_else(|| st.goal_snapshot().cloned());
                let rec = (!st.state().goal_active() && snap.is_none())
                    .then(|| st.state().recoverable_goal().cloned())
                    .flatten();
                (st.state().goal_active(), snap, rec)
            })
            .unwrap_or((false, None, None));
        let (status_key, status_bg, status_fg) = if goal_active {
            ("goals.statusActive", t.accent_soft, t.accent)
        } else if let Some(rec) = recoverable.as_ref() {
            let k = match rec.state.status {
                zhuye_protocol::GoalStatus::Blocked => "harness.corner.goal.status.blocked",
                zhuye_protocol::GoalStatus::BudgetLimited => {
                    "harness.corner.goal.status.budgetLimited"
                }
                zhuye_protocol::GoalStatus::Complete => "harness.corner.goal.status.complete",
                zhuye_protocol::GoalStatus::Paused | zhuye_protocol::GoalStatus::Active => {
                    "harness.corner.goal.status.paused"
                }
            };
            (k, t.warn_bg, t.warn)
        } else {
            ("goals.statusIdle", t.fill, t.fg_3)
        };

        div()
            .id("goals-page-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .px(px(20.0))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                icon_btn("goals-back", IconName::ArrowLeft, false, &t)
                                    .on_click(|_, _, cx| NavController::go_chat(cx)),
                            )
                            .child(
                                Icon::new(IconName::CircleCheck)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.goals", cx)),
                            )
                            .child(badge_pill(tr(status_key, cx), status_bg, status_fg, &t)),
                    )
                    .when(goal_active, |row| {
                        let can_continue = cx.try_global::<AgentStoreHandle>().is_some_and(|h| {
                            let st = h.0.read(cx).state();
                            snapshot
                                .as_ref()
                                .is_some_and(|s| s.status == zhuye_protocol::GoalStatus::Active)
                                && !crate::stores::queue::select_is_turn_running(st)
                                && !st.awaiting_continuation()
                                && !crate::stores::queue::select_has_auto_wake_background_task(st)
                        });
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(can_continue, |r| {
                                    r.child(
                                        pill_btn(
                                            "goals-continue",
                                            tr("harness.corner.goal.continue", cx),
                                            true,
                                            &t,
                                        )
                                        .on_click(|_, _, cx| {
                                            crate::ui::conversation::chat_goal::trigger_continue_mounted_goal(cx);
                                            NavController::go_chat(cx);
                                        }),
                                    )
                                })
                                .child(
                                    pill_btn(
                                        "goals-exit",
                                        tr("harness.corner.goal.exit", cx),
                                        false,
                                        &t,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.exit_goal(cx))),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .id("goals-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // ① 启动目标模式表单
                    .child(
                        div()
                            .p(px(14.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("goals.formTitle", cx)),
                            )
                            .child(Input::new(&self.goal_in))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(div().flex_1().child(Input::new(&self.verify_in)))
                                    .child(div().w(px(180.0)).child(Input::new(&self.budget_in)))
                                    .child(
                                        pill_btn("goals-start", tr("goals.startBtn", cx), true, &t)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.start_goal(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    // ①-b 可恢复的历史 Goal 断点（模型断费/404/中断后原地接续）
                    .when_some(recoverable, |d, rec| {
                        let meta_line = goal_resume_meta_line(&rec, cx);
                        let st_cont = rec.state.clone();
                        let st_only = rec.state.clone();
                        let st_dismiss = rec.state.clone();
                        d.child(
                            div()
                                .id("goals-recoverable-card")
                                .debug_selector(|| "goals-recoverable-card".into())
                                .p(px(14.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.warn)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(t.fs_sm))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(t.fg)
                                                .child(tr("goals.recoverableHeading", cx)),
                                        )
                                        .child(badge_pill(
                                            tr(status_key, cx),
                                            status_bg,
                                            status_fg,
                                            &t,
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .text_color(t.fg_2)
                                        .child(rec.state.goal.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_3)
                                        .child(meta_line),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            pill_btn(
                                                "goals-resume-continue",
                                                tr("chat.goalResume.resumeAndContinue", cx),
                                                true,
                                                &t,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    trigger_resume_goal(st_cont.clone(), true, cx);
                                                    NavController::go_chat(cx);
                                                },
                                            ),
                                        )
                                        .child(
                                            pill_btn(
                                                "goals-resume-only",
                                                tr("chat.goalResume.resumeOnly", cx),
                                                false,
                                                &t,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    trigger_resume_goal(st_only.clone(), false, cx);
                                                },
                                            ),
                                        )
                                        .child(
                                            pill_btn(
                                                "goals-dismiss",
                                                tr("chat.goalResume.dismiss", cx),
                                                false,
                                                &t,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    trigger_dismiss_goal(st_dismiss.clone(), cx);
                                                },
                                            ),
                                        ),
                                ),
                        )
                    })
                    // ② 运行态快照与校验历史
                    .when_some(snapshot, |d, snap| {
                        d.child(
                            div()
                                .p(px(14.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.accent_line)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(t.fs_base))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(t.fg)
                                                .child(snap.goal),
                                        )
                                        .child(badge_pill(
                                            snap.status.as_str(),
                                            t.accent_soft,
                                            t.accent,
                                            &t,
                                        )),
                                )
                                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(
                                    format!(
                                            "轮次: {} · Token: {}{} · 连续阻塞: {}",
                                            snap.turn_count,
                                            snap.tokens_used,
                                            snap.token_budget
                                                .map(|b| format!(" / {b}"))
                                                .unwrap_or_default(),
                                            snap.consecutive_blocked_turns
                                        ),
                                ))
                                .children(snap.turns.iter().rev().take(8).map(|rec| {
                                    let verdict_txt = match &rec.verdict {
                                        GoalVerdict::Met { evidence } => {
                                            format!(
                                                "MET: {}",
                                                evidence.first().map(String::as_str).unwrap_or("")
                                            )
                                        }
                                        GoalVerdict::Unmet { remaining } => {
                                            format!(
                                                "UNMET: {}",
                                                remaining.first().map(String::as_str).unwrap_or("")
                                            )
                                        }
                                        GoalVerdict::Blocked { reason } => tr_vars(
                                            "goals.blockedToast",
                                            &[("reason", reason.clone())],
                                            cx,
                                        ),
                                    };
                                    div()
                                        .p(px(8.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.bg_2)
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(t.fs_xs))
                                        .child(div().text_color(t.fg_2).child(format!(
                                            "#{} · {}",
                                            rec.turn_index, verdict_txt
                                        )))
                                        .child(
                                            div().text_color(t.fg_4).child(format!(
                                                "{} tok",
                                                rec.tokens_used_this_turn
                                            )),
                                        )
                                })),
                        )
                    }),
            )
    }
}
