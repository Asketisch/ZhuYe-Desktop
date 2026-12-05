//! Composer 接管交互区（工具/Hook 审批 + AskUser 输入 + MCP Elicitation，问答向导拆至 `takeover_question`）。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::{McpElicitationResponse, ReviewDecision};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::{PendingApproval, PendingAskUser, PendingElicitation};
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr};

/// 占据输入框位置的交互接管面板（按 审批 > 问答 > 询问 > Elicitation 优先级呈现首项）。
pub struct TakeoversView {
    pub(crate) active_question_id: String,
    pub(crate) active_q_tab: usize,
    pub(crate) selected_options: BTreeMap<usize, BTreeSet<usize>>,
    pub(crate) custom_texts: BTreeMap<usize, String>,
    pub(crate) question_custom_input: Entity<InputState>,
    ask_user_input: Entity<InputState>,
    active_ask_id: String,
    elicitation_input: Entity<InputState>,
    active_elicit_id: String,
}

impl TakeoversView {
    /// 构造交互接管视图并初始化各类输入状态。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let q_ph = tr("question.customPlaceholder", cx);
        let ask_ph = tr("modal.askUser.placeholder", cx);
        let elicit_ph = tr("question.detailsPlaceholder", cx);
        let question_custom_input = cx.new(|cx| InputState::new(window, cx).placeholder(q_ph));
        let ask_user_input = cx.new(|cx| InputState::new(window, cx).placeholder(ask_ph));
        let elicitation_input = cx.new(|cx| InputState::new(window, cx).placeholder(elicit_ph));

        // 状态库更新时同步接管面板待确认条目
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
        // 监听语言切换，实时更新各接管表单占位符
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let q_ph = tr("question.customPlaceholder", cx);
            let ask_ph = tr("modal.askUser.placeholder", cx);
            let elicit_ph = tr("question.detailsPlaceholder", cx);
            this.question_custom_input
                .update(cx, |st, cx| st.set_placeholder(q_ph, window, cx));
            this.ask_user_input
                .update(cx, |st, cx| st.set_placeholder(ask_ph, window, cx));
            this.elicitation_input
                .update(cx, |st, cx| st.set_placeholder(elicit_ph, window, cx));
            cx.notify();
        })
        .detach();

        cx.subscribe(&question_custom_input, |this, ent, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = ent.read(cx).value().to_string();
                let tab = this.active_q_tab;
                if this.custom_texts.get(&tab).map(String::as_str) != Some(text.as_str()) {
                    this.custom_texts.insert(tab, text);
                    cx.notify();
                }
            }
        })
        .detach();

        Self {
            active_question_id: String::new(),
            active_q_tab: 0,
            selected_options: BTreeMap::new(),
            custom_texts: BTreeMap::new(),
            question_custom_input,
            ask_user_input,
            active_ask_id: String::new(),
            elicitation_input,
            active_elicit_id: String::new(),
        }
    }

    fn render_approval(
        &self,
        ap: &PendingApproval,
        t: &ZhuyeTheme,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let is_hook = matches!(ap.kind, crate::stores::types::PendingApprovalKind::Hook);
        let (id_a, id_s, id_d) = (ap.id.clone(), ap.id.clone(), ap.id.clone());

        takeover_shell(
            IconName::TriangleAlert,
            tr("modal.approval.title", cx),
            t.warn,
            t,
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(badge_pill(ap.title.clone(), t.warn_bg, t.warn, t))
                .when(is_hook, |el| {
                    el.child(badge_pill(tr("approval.hookBadge", cx), t.fill, t.fg_3, t))
                }),
        )
        .when(!ap.preview.trim().is_empty(), |el| {
            el.child(
                div()
                    .p(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg)
                    .border_1()
                    .border_color(t.line)
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(ap.preview.clone()),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    pill_btn("takeover-allow-once", tr("approval.approve", cx), true, t).on_click(
                        move |_, _, cx| {
                            respond_approval(id_a.clone(), is_hook, ReviewDecision::Approve, cx);
                        },
                    ),
                )
                .child(
                    pill_btn(
                        "takeover-allow-session",
                        tr("approval.approveSession", cx),
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        respond_approval(
                            id_s.clone(),
                            is_hook,
                            ReviewDecision::ApproveForSession,
                            cx,
                        );
                    }),
                )
                .child(
                    danger_btn("takeover-deny", tr("approval.deny", cx), t).on_click(
                        move |_, _, cx| {
                            respond_approval(
                                id_d.clone(),
                                is_hook,
                                ReviewDecision::Deny {
                                    reason: tr("approval.deniedByUser", cx),
                                },
                                cx,
                            );
                        },
                    ),
                ),
        )
        .into_any_element()
    }

    fn render_ask_user(
        &mut self,
        ask: &PendingAskUser,
        window: &mut Window,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if self.active_ask_id != ask.id {
            self.active_ask_id = ask.id.clone();
            self.ask_user_input
                .update(cx, |st, cx| st.set_value("", window, cx));
        }
        let id = ask.id.clone();
        takeover_shell(IconName::User, tr("question.title", cx), t.accent, t)
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg)
                    .child(ask.prompt.clone()),
            )
            .child(Input::new(&self.ask_user_input))
            .child(div().flex().justify_end().child(
                pill_btn("ask-user-submit", tr("common.submit", cx), true, t).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let val = this.ask_user_input.read(cx).value().to_string();
                        if let (Some(host), Some(store_h)) = (
                            cx.try_global::<HostRuntime>().cloned(),
                            cx.try_global::<AgentStoreHandle>().cloned(),
                        ) {
                            store_h.0.update(cx, |store, cx| {
                                store.respond_ask_user(id.clone(), val, host.agent.clone(), cx);
                            });
                        }
                    }),
                ),
            ))
            .into_any_element()
    }

    fn render_elicitation(
        &mut self,
        elicit: &PendingElicitation,
        window: &mut Window,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if self.active_elicit_id != elicit.id {
            self.active_elicit_id = elicit.id.clone();
            self.elicitation_input
                .update(cx, |st, cx| st.set_value("", window, cx));
        }
        let (id_ok, id_no) = (elicit.id.clone(), elicit.id.clone());
        takeover_shell(
            IconName::Network,
            format!("MCP · {}", elicit.server),
            t.accent,
            t,
        )
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_2)
                .child(elicit.message.clone()),
        )
        .child(Input::new(&self.elicitation_input))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    pill_btn("elicit-accept", tr("common.confirm", cx), true, t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let text = this.elicitation_input.read(cx).value().to_string();
                            let body = (!text.trim().is_empty())
                                .then(|| serde_json::json!({ "value": text }));
                            respond_elicit(id_ok.clone(), "accept", body, cx);
                        }),
                    ),
                )
                .child(
                    danger_btn("elicit-decline", tr("common.cancel", cx), t).on_click(
                        move |_, _, cx| respond_elicit(id_no.clone(), "decline", None, cx),
                    ),
                ),
        )
        .into_any_element()
    }
}

impl Render for TakeoversView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let Some(takeover) = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state().first_pending_takeover())
        else {
            return div().into_any_element();
        };

        match takeover {
            crate::stores::state_accessors::PendingTakeover::Approval(ref ap) => {
                self.render_approval(ap, &t, cx)
            }
            crate::stores::state_accessors::PendingTakeover::Question(ref q) => {
                self.render_question(q, window, &t, cx)
            }
            crate::stores::state_accessors::PendingTakeover::AskUser(ref ask) => {
                self.render_ask_user(ask, window, &t, cx)
            }
            crate::stores::state_accessors::PendingTakeover::Elicitation(ref elicit) => {
                self.render_elicitation(elicit, window, &t, cx)
            }
            crate::stores::state_accessors::PendingTakeover::Plan => {
                crate::ui::input::popovers::render_plan_approval_bar(&t, cx)
            }
        }
    }
}

pub(crate) fn takeover_shell(
    icon: IconName,
    title: impl Into<String>,
    accent: gpui_kit::Hsla,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .w_full()
        .max_w(px(760.0))
        .p(px(14.0))
        .rounded(px(RADIUS_LG))
        .bg(t.surface)
        .border_1()
        .border_color(accent.opacity(0.45))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(Icon::new(icon).size(px(15.0)).text_color(accent))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(title.into()),
                ),
        )
}

fn respond_approval(id: String, is_hook: bool, decision: ReviewDecision, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    store_h.0.update(cx, |store, cx| {
        store.respond_approval(id, is_hook, decision, host.agent.clone(), cx);
    });
}

fn respond_elicit(id: String, action: &str, content: Option<serde_json::Value>, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    store_h.0.update(cx, |store, cx| {
        store.respond_elicitation(
            McpElicitationResponse {
                id,
                action: action.to_string(),
                content,
            },
            host.agent.clone(),
            cx,
        );
    });
}
