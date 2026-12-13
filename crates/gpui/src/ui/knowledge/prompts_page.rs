//! 快捷提示词模板库与当前模型实际生效 System Prompt 查看器（`/prompts`）。

use std::collections::HashSet;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::prompts::EffectivePrompt;
use zhuye_protocol::UserInputItem;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr, tr_vars};

struct PromptPreset {
    id: &'static str,
    name_key: &'static str,
    desc_key: &'static str,
    body_key: &'static str,
}

const PRESETS: &[PromptPreset] = &[
    PromptPreset {
        id: "review",
        name_key: "prompts.preset.review.name",
        desc_key: "prompts.preset.review.desc",
        body_key: "prompts.preset.review.body",
    },
    PromptPreset {
        id: "tests",
        name_key: "prompts.preset.tests.name",
        desc_key: "prompts.preset.tests.desc",
        body_key: "prompts.preset.tests.body",
    },
    PromptPreset {
        id: "explain",
        name_key: "prompts.preset.explain.name",
        desc_key: "prompts.preset.explain.desc",
        body_key: "prompts.preset.explain.body",
    },
    PromptPreset {
        id: "refactor",
        name_key: "prompts.preset.refactor.name",
        desc_key: "prompts.preset.refactor.desc",
        body_key: "prompts.preset.refactor.body",
    },
    PromptPreset {
        id: "debug",
        name_key: "prompts.preset.debug.name",
        desc_key: "prompts.preset.debug.desc",
        body_key: "prompts.preset.debug.body",
    },
    PromptPreset {
        id: "plan",
        name_key: "prompts.preset.plan.name",
        desc_key: "prompts.preset.plan.desc",
        body_key: "prompts.preset.plan.body",
    },
];

/// Prompts 模板页 + System Prompt Sections 查看器。
pub struct PromptsPageView {
    expanded: HashSet<String>,
    effective: Option<EffectivePrompt>,
    show_effective: bool,
    loaded: bool,
}

impl PromptsPageView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            expanded: HashSet::new(),
            effective: None,
            show_effective: false,
            loaded: false,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.loaded = true;
        if let Some(host) = cx.try_global::<HostRuntime>() {
            self.effective = Some(services::prompts::get_effective_prompt(&host.agent));
        }
        cx.notify();
    }

    fn send_preset(&self, body: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let items = vec![UserInputItem::Text { text: body.clone() }];
        store_h.0.update(cx, |store, cx| {
            store.submit_user_input(body, items, None, None, host.agent.clone(), cx);
        });
        NavController::go_chat(cx);
    }
}

impl Render for PromptsPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.refresh(cx);
        }
        let t = theme(cx);

        div()
            .id("zhuye-prompts-page")
            .size_full()
            .min_w(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .h(px(44.0))
                    .px(px(18.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                pill_btn("pr-back", tr("settingsPage.back", cx), false, &t)
                                    .on_click(|_, _, cx| NavController::go_chat(cx)),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.prompts", cx)),
                            ),
                    )
                    .child(
                        pill_btn(
                            "pr-eff-toggle",
                            tr("prompts.effectiveBtn", cx),
                            self.show_effective,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_effective = !this.show_effective;
                            this.refresh(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("prompts-scroll-area")
                    .flex_1()
                    .w_full()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when(self.show_effective, |el| {
                        el.when_some(self.effective.clone(), |el, eff| {
                            el.child(
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .p(px(12.0))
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
                                            .gap(px(8.0))
                                            .child(badge_pill(
                                                &eff.model,
                                                t.accent_bg,
                                                t.accent,
                                                &t,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_4)
                                                    .child(tr_vars(
                                                        "prompts.sectionsCount",
                                                        &[(
                                                            "count",
                                                            eff.sections.len().to_string(),
                                                        )],
                                                        cx,
                                                    )),
                                            ),
                                    )
                                    .children(eff.sections.into_iter().map(|sec| {
                                        div()
                                            .p(px(8.0))
                                            .rounded(px(RADIUS_SM))
                                            .bg(t.bg)
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.0))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(t.fg_2)
                                                    .child(sec.key),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_3)
                                                    .child(
                                                        sec.content
                                                            .chars()
                                                            .take(400)
                                                            .collect::<String>(),
                                                    ),
                                            )
                                    })),
                            )
                        })
                    })
                    .children(PRESETS.iter().map(|p| {
                        let open = self.expanded.contains(p.id);
                        let pid = p.id.to_string();
                        let name = tr(p.name_key, cx);
                        let desc = tr(p.desc_key, cx);
                        let body = tr(p.body_key, cx);
                        let body_send = body.clone();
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
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_sm))
                                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                    .text_color(t.fg)
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_3)
                                                    .child(desc),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                pill_btn(
                                                    format!("pr-tog-{}", p.id),
                                                    if open {
                                                        tr("common.hide", cx)
                                                    } else {
                                                        tr("common.preview", cx)
                                                    },
                                                    false,
                                                    &t,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if !this.expanded.remove(&pid) {
                                                        this.expanded.insert(pid.clone());
                                                    }
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                pill_btn(
                                                    format!("pr-send-{}", p.id),
                                                    tr("common.send", cx),
                                                    true,
                                                    &t,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.send_preset(body_send.clone(), cx);
                                                })),
                                            ),
                                    ),
                            )
                            .when(open, |el| {
                                el.child(
                                    div()
                                        .p(px(10.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.bg)
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_2)
                                        .child(body),
                                )
                            })
                    })),
            )
    }
}
