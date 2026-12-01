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
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr};

struct PromptPreset {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    body: &'static str,
}

const PRESETS: &[PromptPreset] = &[
    PromptPreset {
        id: "review",
        name: "Review code",
        description: "审查当前工作区的代码（查找 bug / 安全隐患 / 风格问题）",
        body: "请审查当前工作区的代码，关注：潜在的 bug、安全问题、风格一致性。先列出你审查的文件，再给出具体建议。",
    },
    PromptPreset {
        id: "tests",
        name: "Write tests",
        description: "为最近修改的代码补充单元测试并验证通过",
        body: "请先用 git diff 查看最近修改，然后为修改的函数补充单元测试。运行测试确认通过。",
    },
    PromptPreset {
        id: "explain",
        name: "Explain architecture",
        description: "解释当前项目目录与模块架构",
        body: "请阅读项目根目录的关键文件（README、Cargo.toml/package.json、入口），用简洁的中文解释这个项目的架构和模块职责。",
    },
    PromptPreset {
        id: "refactor",
        name: "Refactor",
        description: "重构指定代码以提升可读性与可维护性",
        body: "我想重构代码以提升可读性和可维护性。请先问我具体想重构哪个文件或模块，然后给出重构方案。",
    },
    PromptPreset {
        id: "debug",
        name: "Debug error",
        description: "定位并修复特定错误或崩溃根因",
        body: "我遇到了一个错误。请先问我错误信息和复现步骤，然后帮我定位根因并修复。",
    },
    PromptPreset {
        id: "plan",
        name: "Plan a feature",
        description: "进入规划模式拆解新功能实施计划",
        body: "我想实现一个新功能。请先进入 plan 模式了解需求，再给出分步骤实现计划供我审批。",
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
                            "Effective System Prompt",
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
                    .id("prompts-scroll")
                    .flex_1()
                    .overflow_y_scrollbar()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .when(self.show_effective, |el| {
                        el.when_some(self.effective.clone(), |el, eff| {
                            el.child(
                                div()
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
                                                    .child(format!(
                                                        "{} sections",
                                                        eff.sections.len()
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
                        let body = p.body.to_string();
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
                                                    .child(p.name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_xs))
                                                    .text_color(t.fg_3)
                                                    .child(p.description),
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
                                                    if open { "Hide" } else { "Preview" },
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
                                                    "Send",
                                                    true,
                                                    &t,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.send_preset(body.clone(), cx);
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
                                        .child(p.body),
                                )
                            })
                    })),
            )
    }
}
