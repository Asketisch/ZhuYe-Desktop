//! 扩展中心候选技能隔离审批队列与 `PluginUiHints` 动态插槽卡片。

use gpui_kit::{
    App, Context, FontWeight, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::PluginUiHintInfo;
use zhuye_desktop_host::services::skills::SkillCandidateInfo;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr};

impl MarketplacePageView {
    /// 批准工作区 `.zhuye/skills-candidates/` 中的候选技能并原子晋升激活。
    pub(in crate::ui::knowledge) fn promote_candidate(
        &mut self,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::skills::promote_skill_candidate(&agent, &name).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(_)) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            let msg = tr("marketplace.candidatePromoted", cx);
                            h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
                        }
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 拒绝工作区 `.zhuye/skills-candidates/` 中的候选技能并留存原因。
    pub(in crate::ui::knowledge) fn reject_candidate(
        &mut self,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::skills::reject_skill_candidate(
                        &agent,
                        &name,
                        Some("rejected by user from desktop"),
                    )
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(_)) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            let msg = tr("marketplace.candidateRejected", cx);
                            h.0.update(cx, |s, cx| s.push_toast(ToastKind::Info, msg, cx));
                        }
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// 渲染工作区 `.zhuye/skills-candidates/` 待审与历史候选技能队列。
pub(in crate::ui::knowledge) fn render_skill_candidates_card<FPromote, FReject>(
    candidates: &[SkillCandidateInfo],
    t: &ZhuyeTheme,
    cx: &App,
    on_promote: FPromote,
    on_reject: FReject,
) -> impl IntoElement
where
    FPromote: Fn(String, &mut Window, &mut App) + Clone + 'static,
    FReject: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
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
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg_2)
                        .child(tr("marketplace.candidatesTitle", cx)),
                )
                .child(badge_pill(candidates.len().to_string(), t.fill, t.fg_3, t)),
        )
        .when(candidates.is_empty(), |card| {
            card.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(tr("marketplace.candidatesEmpty", cx)),
            )
        })
        .children(candidates.iter().enumerate().map(|(i, c)| {
            let (n1, n2) = (c.name.clone(), c.name.clone());
            let cb_ok = on_promote.clone();
            let cb_no = on_reject.clone();
            let pending = c.status == "pending";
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
                        .flex_1()
                        .min_w(px(0.0))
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
                                        .text_size(px(t.fs_xs))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(c.name.clone()),
                                )
                                .child(badge_pill(
                                    &c.status,
                                    if pending { t.warn_bg } else { t.surface_2 },
                                    if pending { t.warn } else { t.fg_3 },
                                    t,
                                ))
                                .when(c.scan_blocked, |row| {
                                    row.child(badge_pill("blocked", t.danger_bg, t.danger, t))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs - 1.0))
                                .text_color(t.fg_3)
                                .child(format!("{} · {}", c.description, c.scan_summary)),
                        ),
                )
                .when(pending, |row| {
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(!c.scan_blocked, |btns| {
                                btns.child(
                                    pill_btn(
                                        format!("cand-promote-{i}"),
                                        tr("marketplace.promoteCandidate", cx),
                                        true,
                                        t,
                                    )
                                    .on_click(move |_, w, cx| cb_ok(n1.clone(), w, cx)),
                                )
                            })
                            .child(
                                danger_btn(
                                    format!("cand-reject-{i}"),
                                    tr("marketplace.rejectCandidate", cx),
                                    t,
                                )
                                .on_click(move |_, w, cx| cb_no(n2.clone(), w, cx)),
                            ),
                    )
                })
        }))
}

/// 渲染所有挂载运行时插件声明的 UI 扩展插槽（`PluginUiHints`）。
pub(in crate::ui::knowledge) fn render_plugin_ui_hints_card(
    hints: &[PluginUiHintInfo],
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.fg_2)
                        .child(tr("marketplace.uiHintsTitle", cx)),
                )
                .child(badge_pill(hints.len().to_string(), t.fill, t.fg_3, t)),
        )
        .children(hints.iter().map(|h| {
            div()
                .px(px(8.0))
                .py(px(6.0))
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
                        .gap(px(6.0))
                        .child(badge_pill(&h.slot, t.accent_soft, t.accent, t))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg)
                                .child(format!("{} · {}", h.plugin, h.label)),
                        ),
                )
                .when_some(h.command.clone(), |row, cmd| {
                    let cmd_jump = cmd.clone();
                    row.child(
                        pill_btn(format!("uh-cmd-{}-{}", h.plugin, h.id), cmd, false, t).on_click(
                            move |_, _, cx| {
                                NavController::open_chat_with_prefill(format!("{cmd_jump} "), cx);
                            },
                        ),
                    )
                })
        }))
}
