//! Cron 定时调度与 Autopilot 自动巡航配置面板。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::orchestration::CronJobSpec;

use super::fmt_epoch_ms;
use super::workflows_tab::WorkflowsTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr};

impl WorkflowsTabState {
    fn create_cron_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let expr = self.cron_expr_in.read(cx).value().trim().to_string();
        let prompt = self.cron_prompt_in.read(cx).value().trim().to_string();
        let nm = self.cron_name_in.read(cx).value().trim().to_string();
        match services::orchestration::create_schedule(
            &host.agent,
            &expr,
            &prompt,
            (!nm.is_empty()).then_some(nm),
        ) {
            Ok(_) => {
                self.cron_prompt_in
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.refresh(cx);
            }
            Err(e) => ToastDispatch::error(cx, e.msg),
        }
    }

    fn save_autopilot(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>() else {
            return;
        };
        self.autopilot_cfg.schedule = self.ap_expr_in.read(cx).value().trim().to_string();
        self.autopilot_cfg.task_template = self.ap_tpl_in.read(cx).value().to_string();
        match services::orchestration::save_autopilot_config(&host.agent, &self.autopilot_cfg) {
            Ok(()) => ToastDispatch::info(cx, "Autopilot 配置已保存"),
            Err(e) => ToastDispatch::error(cx, e.msg),
        }
    }

    /// 渲染 Schedule（Cron 定时任务）与 Autopilot 配置子视图。
    pub(super) fn render_schedule_and_autopilot(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(self.render_cron_section(t, cx))
            .child(self.render_autopilot_section(t, cx))
    }

    fn render_cron_section(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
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
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("schedule.title", cx)),
                    )
                    .when_some(self.sched_status.clone(), |row, st| {
                        row.child(badge_pill(
                            format!("{}/{} {}", st.enabled, st.total, st.status),
                            t.fill,
                            t.fg_2,
                            t,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_wrap()
                    .child(div().w(px(130.0)).child(Input::new(&self.cron_expr_in)))
                    .child(div().flex_1().child(Input::new(&self.cron_prompt_in)))
                    .child(div().w(px(140.0)).child(Input::new(&self.cron_name_in)))
                    .child(
                        pill_btn("cron-add", tr("schedule.create", cx), true, t).on_click(
                            cx.listener(|this, _, window, cx| this.create_cron_job(window, cx)),
                        ),
                    ),
            )
            .children(self.jobs.iter().map(|job| self.render_cron_row(job, t, cx)))
    }

    fn render_cron_row(
        &self,
        job: &CronJobSpec,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let id_toggle = job.id.clone();
        let id_del = job.id.clone();
        let next_enabled = !job.enabled;
        div()
            .p(px(8.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(badge_pill(job.schedule.clone(), t.fill, t.accent, t))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(job.prompt.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("cron-tg-{}", job.id)),
                            if job.enabled {
                                tr("schedule.enabled", cx)
                            } else {
                                tr("schedule.disabled", cx)
                            },
                            job.enabled,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(host) = cx.try_global::<HostRuntime>() {
                                let _ = services::orchestration::update_schedule(
                                    &host.agent,
                                    &id_toggle,
                                    None,
                                    None,
                                    None,
                                    Some(next_enabled),
                                );
                                this.refresh(cx);
                            }
                        })),
                    )
                    .child(
                        icon_btn(
                            gpui_kit::SharedString::from(format!("cron-rm-{}", job.id)),
                            IconName::Delete,
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(host) = cx.try_global::<HostRuntime>() {
                                let _ =
                                    services::orchestration::remove_schedule(&host.agent, &id_del);
                                this.refresh(cx);
                            }
                        })),
                    ),
            )
    }

    fn render_autopilot_section(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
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
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("autopilot.title", cx)),
                    )
                    .child(
                        pill_btn(
                            "ap-enable",
                            if self.autopilot_cfg.enabled {
                                tr("autopilot.enabled", cx)
                            } else {
                                tr("autopilot.disabled", cx)
                            },
                            self.autopilot_cfg.enabled,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.autopilot_cfg.enabled = !this.autopilot_cfg.enabled;
                            cx.notify();
                        })),
                    ),
            )
            .child(Input::new(&self.ap_expr_in))
            .child(Textarea::new(&self.ap_tpl_in))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.0))
                    .child(
                        pill_btn("ap-clear", tr("workflows.clearHistory", cx), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(host) = cx.try_global::<HostRuntime>() {
                                    let _ = services::orchestration::clear_autopilot_history(
                                        &host.agent,
                                    );
                                    this.refresh(cx);
                                }
                            }),
                        ),
                    )
                    .child(
                        pill_btn("ap-save", tr("common.save", cx), true, t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_autopilot(cx))),
                    ),
            )
            .children(self.autopilot_history.iter().take(6).map(|run| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(format!(
                        "{} · {:?}",
                        fmt_epoch_ms(run.executed_at_ms),
                        run.status
                    ))
                    .child(run.error.clone().unwrap_or_default())
            }))
    }
}
