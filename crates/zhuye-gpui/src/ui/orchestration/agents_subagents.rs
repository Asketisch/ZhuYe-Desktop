//! 子代理 Markdown 规格（Specs）管理与实时泳道（Lanes）状态渲染。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::event_msg::{SubagentRunStateMirror, SubagentStatusSnapshot};

use super::agents_tab::AgentsTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr, tr_vars};

impl AgentsTabState {
    fn save_spec(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let role = self.spec_role_in.read(cx).value().trim().to_string();
        let md = self.spec_md_in.read(cx).value().to_string();
        let agent = host.agent;
        let res = services::agents::save_subagent_spec(&agent, &role, &md);
        match res {
            Ok(()) => {
                self.spec_editing = false;
                let msg = tr("agents.subSaved", cx);
                ToastDispatch::info(cx, msg);
                self.refresh(cx);
            }
            Err(e) => ToastDispatch::error(cx, e.msg),
        }
    }

    /// 渲染「子代理规格（Subagents）」子分页。
    pub(super) fn render_subagents_tab(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_2)
                            .child(tr("agents.tab.subagents", cx)),
                    )
                    .child(pill_btn("subagent-new", tr("agents.new", cx), true, t).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.spec_editing = !this.spec_editing;
                            if this.spec_editing {
                                this.spec_role_in
                                    .update(cx, |s, cx| s.set_value("reviewer", window, cx));
                                this.spec_md_in.update(cx, |s, cx| {
                                    s.set_value(
                                        "---\nname: Reviewer\nrole: reviewer\n---\nReview code changes concisely.",
                                        window,
                                        cx,
                                    )
                                });
                            }
                            cx.notify();
                        }),
                    )),
            )
            .when(self.spec_editing, |this| {
                this.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(Input::new(&self.spec_role_in))
                        .child(Textarea::new(&self.spec_md_in))
                        .child(
                            div().flex().justify_end().gap(px(6.0)).child(
                                pill_btn("spec-save", tr("common.save", cx), true, t)
                                    .on_click(cx.listener(|this, _, _, cx| this.save_spec(cx))),
                            ),
                        ),
                )
            })
            .children(self.specs.iter().map(|spec| {
                let role_del = spec.role.clone();
                let is_proj =
                    spec.source == services::agents::SubagentSpecSource::ProjectMarkdown;
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(t.fs_sm))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(format!("call_{} ({})", spec.role, spec.name)),
                                    )
                                    .child(badge_pill(
                                        format!("{:?}", spec.source),
                                        t.fill,
                                        t.fg_3,
                                        t,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(tr_vars(
                                        "agents.toolsLabel",
                                        &[("tools", spec.allowed_tools.join(", "))],
                                        cx,
                                    )),
                            ),
                    )
                    .when(is_proj, |row| {
                        row.child(
                            icon_btn(
                                gpui_kit::SharedString::from(format!("del-spec-{}", spec.role)),
                                IconName::Delete,
                                false,
                                t,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(host) = cx.try_global::<HostRuntime>() {
                                    let _ = services::agents::delete_subagent_spec(
                                        &host.agent,
                                        &role_del,
                                    );
                                    this.refresh(cx);
                                }
                            })),
                        )
                    })
            }))
    }

    /// 渲染「实时泳道（Lanes）」子分页。
    pub(super) fn render_lanes_tab(
        &self,
        lanes: Vec<SubagentStatusSnapshot>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(lanes.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(16.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("harness.lanes.empty", cx)),
                )
            })
            .children(lanes.into_iter().map(|lane| {
                let is_running = lane.state == SubagentRunStateMirror::Running;
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(format!("{} ({})", lane.role, lane.child_id)),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(tr_vars(
                                        "agents.lanesIter",
                                        &[
                                            ("tokens", lane.total_tokens.to_string()),
                                            ("iter", lane.iteration.to_string()),
                                        ],
                                        cx,
                                    )),
                            ),
                    )
                    .child(badge_pill(
                        tr(
                            if is_running {
                                "common.running"
                            } else {
                                "common.done"
                            },
                            cx,
                        ),
                        if is_running { t.accent_soft } else { t.fill },
                        if is_running { t.accent } else { t.fg_3 },
                        t,
                    ))
            }))
    }
}
