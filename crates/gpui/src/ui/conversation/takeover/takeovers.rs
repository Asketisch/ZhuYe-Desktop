//! Composer 接管交互区（工具/Hook 审批 + AskUser 输入；问答向导拆至 `takeover_question`，
//! MCP Elicitation 面板拆至 `takeover_elicitation`）。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_protocol::{McpElicitationResponse, ReviewDecision};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::{PendingApproval, PendingAskUser};
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::takeover_elicitation::FormError;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr, tr_vars};

/// 占据输入框位置的交互接管面板（按 审批 > 问答 > 询问 > Elicitation 优先级呈现首项）。
pub struct TakeoversView {
    pub(crate) active_question_id: String,
    pub(crate) active_q_tab: usize,
    pub(crate) selected_options: BTreeMap<usize, BTreeSet<usize>>,
    pub(crate) custom_texts: BTreeMap<usize, String>,
    pub(crate) question_custom_input: Entity<InputState>,
    ask_user_input: Entity<InputState>,
    active_ask_id: String,
    /// Elicitation 表单里文本 / 数值字段的输入框（按字段声明序）。
    pub(crate) elicit_inputs: Vec<Entity<InputState>>,
    /// Elicitation 布尔字段的开关值（字段名 → 是否开启）。
    pub(crate) elicit_bools: BTreeMap<String, bool>,
    /// Elicitation 枚举字段的已选候选项（字段名 → 候选项集合）。
    pub(crate) elicit_selected: BTreeMap<String, BTreeSet<String>>,
    /// 已同步输入状态的 Elicitation 请求 id。
    pub(crate) active_elicit_id: String,
    /// 表单校验未通过的原因：面板给出对应提示且不放行。
    pub(crate) elicit_error: Option<FormError>,
    /// 正在内联编辑参数审批的请求 ID（`ReviewDecision::ApproveEdited`）。
    pub(crate) editing_approval_id: Option<String>,
    /// 审批参数编辑输入框（JSON）。
    pub(crate) approval_args_editor: Entity<TextareaState>,
    /// 参数 JSON 解析失败提示。
    pub(crate) approval_edit_error: Option<String>,
}

impl TakeoversView {
    /// 构造交互接管视图并初始化各类输入状态。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let q_ph = tr("question.customPlaceholder", cx);
        let ask_ph = tr("modal.askUser.placeholder", cx);
        let question_custom_input = cx.new(|cx| InputState::new(window, cx).placeholder(q_ph));
        let ask_user_input = cx.new(|cx| InputState::new(window, cx).placeholder(ask_ph));
        let approval_args_editor = cx.new(|cx| TextareaState::new(window, cx));

        // 状态库更新时同步接管面板待确认条目；Elicitation 的输入框实体需要
        // window 才能创建，故在这里的回调里按需重建，不在 render 期创建。
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe_in(&store, window, |this, store, window, cx| {
                let pending = store.read(cx).state().first_pending_takeover();
                this.sync_elicitation(pending.as_ref(), window, cx);
                cx.notify();
            })
            .detach();
        }
        // 监听语言切换，实时更新各接管表单占位符
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let q_ph = tr("question.customPlaceholder", cx);
            let ask_ph = tr("modal.askUser.placeholder", cx);
            this.question_custom_input
                .update(cx, |st, cx| st.set_placeholder(q_ph, window, cx));
            this.ask_user_input
                .update(cx, |st, cx| st.set_placeholder(ask_ph, window, cx));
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

        let mut this = Self {
            active_question_id: String::new(),
            active_q_tab: 0,
            selected_options: BTreeMap::new(),
            custom_texts: BTreeMap::new(),
            question_custom_input,
            ask_user_input,
            active_ask_id: String::new(),
            elicit_inputs: Vec::new(),
            elicit_bools: BTreeMap::new(),
            elicit_selected: BTreeMap::new(),
            active_elicit_id: String::new(),
            elicit_error: None,
            editing_approval_id: None,
            approval_args_editor,
            approval_edit_error: None,
        };
        // 视图可能晚于请求创建：先把首个待答的 Elicitation 同步一次。
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            let pending = store.read(cx).state().first_pending_takeover();
            this.sync_elicitation(pending.as_ref(), window, cx);
        }
        this
    }

    fn render_approval(
        &mut self,
        ap: &PendingApproval,
        window: &mut Window,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let is_hook = matches!(ap.kind, crate::stores::types::PendingApprovalKind::Hook);
        let is_editing = self.editing_approval_id.as_deref() == Some(ap.id.as_str());
        let (id_a, id_s, id_d, id_e, id_commit) = (
            ap.id.clone(),
            ap.id.clone(),
            ap.id.clone(),
            ap.id.clone(),
            ap.id.clone(),
        );
        let initial_args_json = ap
            .args
            .as_ref()
            .and_then(|v| serde_json::to_string_pretty(v).ok())
            .unwrap_or_else(|| "{}".to_string());
        let subagent_source = ap.source_role.as_deref().map(|role| {
            let short_id = ap
                .source_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(8).collect::<String>());
            match short_id {
                Some(id) => format!("{role} ({id})"),
                None => role.to_string(),
            }
        });

        let (_, risk_bg, risk_fg) = super::approval_chrome::approval_risk_spec(ap.risk, t);
        takeover_shell(
            IconName::TriangleAlert,
            tr("modal.approval.title", cx),
            risk_fg,
            t,
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(super::approval_chrome::takeover_icon_tile(
                    IconName::TriangleAlert,
                    risk_fg,
                    risk_bg,
                ))
                .child(badge_pill(ap.title.clone(), t.warn_bg, t.warn, t))
                .child(super::approval_chrome::approval_risk_badge(ap.risk, t, cx))
                .when(is_hook, |el| {
                    el.child(badge_pill(tr("approval.hookBadge", cx), t.fill, t.fg_3, t))
                })
                .when_some(subagent_source, |el, source| {
                    el.child(badge_pill(
                        tr_vars("approval.fromSubagent", &[("source", source)], cx),
                        t.accent_bg,
                        t.accent,
                        t,
                    ))
                }),
        )
        .when(!is_editing && !ap.preview.trim().is_empty(), |el| {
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
        .when(is_editing, |el| {
            let _ = window;
            el.child(Textarea::new(&self.approval_args_editor).h(px(110.0)))
                .when_some(self.approval_edit_error.clone(), |box_el, err| {
                    box_el.child(div().text_size(px(t.fs_xs)).text_color(t.danger).child(err))
                })
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .when(!is_editing, |row| {
                    let seed = initial_args_json.clone();
                    row.child(
                        pill_btn("takeover-allow-once", tr("approval.approve", cx), true, t)
                            .on_click(move |_, _, cx| {
                                respond_approval(
                                    id_a.clone(),
                                    is_hook,
                                    ReviewDecision::Approve,
                                    cx,
                                );
                            }),
                    )
                    .when(!is_hook, |r| {
                        r.child(
                            pill_btn("takeover-edit-args", tr("approval.editArgs", cx), false, t)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.editing_approval_id = Some(id_e.clone());
                                    this.approval_edit_error = None;
                                    this.approval_args_editor.update(cx, |st, cx| {
                                        st.set_value(seed.clone(), window, cx)
                                    });
                                    cx.notify();
                                })),
                        )
                    })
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
                })
                .when(is_editing, |row| {
                    row.child(
                        pill_btn(
                            "takeover-approve-edited",
                            tr("approval.applyEditAndAllow", cx),
                            true,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let raw = this.approval_args_editor.read(cx).value().to_string();
                            match serde_json::from_str::<serde_json::Value>(&raw) {
                                Ok(edited_args) => {
                                    this.editing_approval_id = None;
                                    this.approval_edit_error = None;
                                    respond_approval(
                                        id_commit.clone(),
                                        false,
                                        ReviewDecision::ApproveEdited { edited_args },
                                        cx,
                                    );
                                    cx.notify();
                                }
                                Err(_) => {
                                    this.approval_edit_error =
                                        Some(tr("approval.invalidArgsJson", cx));
                                    cx.notify();
                                }
                            }
                        })),
                    )
                    .child(
                        pill_btn(
                            "takeover-cancel-edit",
                            tr("approval.cancelEdit", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.editing_approval_id = None;
                            this.approval_edit_error = None;
                            cx.notify();
                        })),
                    )
                })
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
            let ph = ask
                .placeholder
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| tr("modal.askUser.placeholder", cx));
            let secret = ask.secret;
            self.ask_user_input.update(cx, |st, cx| {
                st.set_value("", window, cx);
                st.set_placeholder(ph, window, cx);
                st.set_masked(secret, window, cx);
            });
        }
        let id = ask.id.clone();
        takeover_shell(IconName::User, tr("question.title", cx), t.accent, t)
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .text_color(t.fg)
                    .child(ask.prompt.clone()),
            )
            .child(
                div()
                    .id(if ask.secret {
                        "ask-user-masked"
                    } else {
                        "ask-user-plain"
                    })
                    .debug_selector(move || {
                        if ask.secret {
                            "ask-user-masked".into()
                        } else {
                            "ask-user-plain".into()
                        }
                    })
                    .child(Input::new(&self.ask_user_input)),
            )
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
                self.render_approval(ap, window, &t, cx)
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

pub(crate) use super::approval_chrome::respond_approval;

/// 提交 Elicitation 回执（`action` 为 `accept` / `decline` / `cancel`）。
pub(crate) fn respond_elicit(
    id: String,
    action: &str,
    content: Option<serde_json::Value>,
    cx: &mut App,
) {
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
