//! Activity 审计时间线与 `@mention` 搜索 / Inbox 面板（内嵌于 TracesPage「Activity & Inbox」档）。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::telemetry::{ActivityEvent, ActivityLevel, ActivityQueryFilter};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::orchestration::fmt_epoch_ms;
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, theme, tr, tr_vars};

/// Activity / Inbox 子页实体。
pub struct ActivityTabState {
    events: Vec<ActivityEvent>,
    level_filter: Option<ActivityLevel>,
    search_in: Entity<InputState>,
}

impl ActivityTabState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph = tr("activity.phSearch", cx);
        let search_in = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.subscribe(&search_in, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.refresh(cx);
            }
        })
        .detach();
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("activity.phSearch", cx);
            this.search_in
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        let mut this = Self {
            events: Vec::new(),
            level_filter: None,
            search_in,
        };
        this.refresh(cx);
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let q = self.search_in.read(cx).value().trim().to_string();
        self.events = if q.is_empty() {
            services::telemetry::list_activity(
                &host.agent,
                ActivityQueryFilter {
                    level: self.level_filter,
                    limit: Some(120),
                    ..Default::default()
                },
            )
        } else {
            services::telemetry::search_activity(&host.agent, &q)
        };
        cx.notify();
    }
}

impl Render for ActivityTabState {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let pending_count = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let s = &h.0.read(cx).state;
                s.pending_approvals.len()
                    + s.pending_questions.len()
                    + s.pending_ask_user.len()
                    + s.pending_elicitations.len()
            })
            .unwrap_or(0);

        let levels = [
            (None, "All"),
            (Some(ActivityLevel::Info), "Info"),
            (Some(ActivityLevel::Warn), "Warn"),
            (Some(ActivityLevel::Error), "Error"),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_wrap()
                    .when(pending_count > 0, |row| {
                        row.child(badge_pill(
                            tr_vars(
                                "activity.pendingInbox",
                                &[("count", pending_count.to_string())],
                                cx,
                            ),
                            t.warn_bg,
                            t.warn,
                            &t,
                        ))
                    })
                    .children(levels.into_iter().map(|(lvl, label)| {
                        pill_btn(
                            gpui_kit::SharedString::from(format!("act-lvl-{label}")),
                            label,
                            self.level_filter == lvl,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.level_filter = lvl;
                            this.refresh(cx);
                        }))
                    }))
                    .child(div().flex_1().child(Input::new(&self.search_in)))
                    .child(
                        pill_btn("act-clear", tr("activity.clearMem", cx), false, &t).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(host) = cx.try_global::<HostRuntime>() {
                                    services::telemetry::clear_activity(&host.agent);
                                    let msg = tr("activity.clearedToast", cx);
                                    ToastDispatch::info(cx, msg);
                                    this.refresh(cx);
                                }
                            }),
                        ),
                    )
                    .child(
                        pill_btn("act-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .when(self.events.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(14.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("activity.empty", cx)),
                )
            })
            .children(self.events.iter().map(|ev| {
                let (bg, fg) = match ev.level {
                    ActivityLevel::Info => (t.fill, t.fg_2),
                    ActivityLevel::Warn => (t.warn_bg, t.warn),
                    ActivityLevel::Error => (t.danger_bg, t.danger),
                };
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(badge_pill(ev.level.as_str(), bg, fg, &t))
                            .child(
                                div().text_size(px(t.fs_xs)).text_color(t.accent).child(
                                    ev.actor
                                        .display_name
                                        .clone()
                                        .unwrap_or_else(|| ev.actor.actor_id.clone()),
                                ),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_2)
                                    .child(ev.summary.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(fmt_epoch_ms(ev.ts_ms)),
                    )
            }))
    }
}
