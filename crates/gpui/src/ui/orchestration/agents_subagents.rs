//! 子代理 Markdown 规格（Specs）管理与实时泳道（Lanes）状态渲染。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_protocol::event_msg::SubagentStatusSnapshot;

use super::agents_tab::AgentsTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{
    ToastDispatch, badge_pill, icon_btn, pill_btn, subagent_state_badge, tr, tr_vars,
};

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
                                        subagent_source_label(spec.source, cx),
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

    /// 渲染「实时泳道（Lanes）」子分页（复刻 affectUI Pro Agent Crew 主从树状连线与状态高亮）。
    pub(super) fn render_lanes_tab(
        &self,
        lanes: Vec<SubagentStatusSnapshot>,
        feed: &[crate::stores::aux_types::SubagentFeedEntry],
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        use zhuye_protocol::event_msg::SubagentRunStateMirror;
        let running_cnt = lanes
            .iter()
            .filter(|l| matches!(l.state, SubagentRunStateMirror::Running))
            .count();
        let total_tok: u64 = lanes.iter().map(|l| l.total_tokens).sum();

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
            .when(!lanes.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(if running_cnt > 0 {
                            t.accent_line
                        } else {
                            t.line
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(crate::ui::motion::pixel_twinkle_mark(
                                    "crew-lead-twinkle",
                                    2.8,
                                    1.4,
                                    t.accent,
                                    running_cnt > 0,
                                ))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("agents.crewLead", cx)),
                                ),
                        )
                        .child(badge_pill(
                            tr_vars(
                                "agents.crewSummary",
                                &[
                                    ("count", lanes.len().to_string()),
                                    ("running", running_cnt.to_string()),
                                    ("tokens", crate::ui::motion::format_ticker_tokens(total_tok)),
                                ],
                                cx,
                            ),
                            t.accent_soft,
                            t.accent,
                            t,
                        )),
                )
            })
            .children({
                let lane_count = lanes.len();
                let latest_by_child: std::collections::HashMap<
                    String,
                    &crate::stores::aux_types::SubagentFeedEntry,
                > = feed
                    .iter()
                    .map(|entry| (entry.child_id.clone(), entry))
                    .collect();
                lanes.into_iter().enumerate().map(move |(idx, lane)| {
                    let is_last = idx + 1 == lane_count;
                    let is_running = matches!(lane.state, SubagentRunStateMirror::Running);
                    let is_failed = matches!(lane.state, SubagentRunStateMirror::Failed);
                    let latest_entry = latest_by_child.get(&lane.child_id).copied();
                    let wire_color = if is_failed {
                        t.danger.opacity(0.65)
                    } else if is_running {
                        t.accent.opacity(0.85)
                    } else {
                        t.line_2
                    };
                    div()
                        .flex()
                        .items_stretch()
                        .pl(px(14.0))
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(px(16.0))
                                .flex_shrink_0()
                                .relative()
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(px(-8.0))
                                        .when(is_last, |v| v.h(px(31.5)))
                                        .when(!is_last, |v| v.bottom(px(0.0)))
                                        .w(px(1.5))
                                        .bg(wire_color),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(px(22.0))
                                        .w(px(16.0))
                                        .h(px(1.5))
                                        .bg(wire_color),
                                )
                                .when(is_running, |w| {
                                    // 仅主节点保留闪烁徽记，子泳道使用静态圆点避免 9*(1+N) 定时器扇出。
                                    w.child(
                                        div()
                                            .absolute()
                                            .left(px(11.0))
                                            .top(px(20.25))
                                            .w(px(5.0))
                                            .h(px(5.0))
                                            .rounded(px(99.0))
                                            .bg(t.accent),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .p(px(10.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(if is_failed {
                                    t.danger.opacity(0.55)
                                } else if is_running {
                                    t.accent_line
                                } else {
                                    t.line
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .min_w(px(0.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(t.fs_sm))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(t.fg)
                                                .child(format!(
                                                    "{} ({})",
                                                    lane.role, lane.child_id
                                                )),
                                        )
                                        .child(
                                            div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(
                                                tr_vars(
                                                    "agents.lanesIter",
                                                    &[
                                                        (
                                                            "tokens",
                                                            crate::ui::motion::format_ticker_tokens(
                                                                lane.total_tokens,
                                                            ),
                                                        ),
                                                        ("iter", lane.iteration.to_string()),
                                                    ],
                                                    cx,
                                                ),
                                            ),
                                        )
                                        .when_some(latest_entry, |col, entry| {
                                            col.child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(t.fs_xs - 1.0))
                                                    .text_color(if entry.is_error {
                                                        t.danger
                                                    } else {
                                                        t.fg_4
                                                    })
                                                    .child(entry.text.clone()),
                                            )
                                        }),
                                )
                                .child(subagent_state_badge(lane.state, true, t, cx)),
                        )
                })
            })
    }
}

fn subagent_source_label(
    source: services::agents::SubagentSpecSource,
    cx: &gpui_kit::App,
) -> &'static str {
    use services::agents::SubagentSpecSource;
    let is_en = matches!(
        crate::i18n::I18nState::current_locale(cx),
        crate::i18n::Locale::En
    );
    match (source, is_en) {
        (SubagentSpecSource::Builtin, true) => "Builtin",
        (SubagentSpecSource::Builtin, false) => "内置",
        (SubagentSpecSource::UserMarkdown, true) => "User",
        (SubagentSpecSource::UserMarkdown, false) => "用户",
        (SubagentSpecSource::ProjectMarkdown, true) => "Project",
        (SubagentSpecSource::ProjectMarkdown, false) => "项目",
        (SubagentSpecSource::Config, true) => "Config",
        (SubagentSpecSource::Config, false) => "配置",
    }
}
