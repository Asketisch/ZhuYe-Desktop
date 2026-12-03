//! Composer 接管交互区的多轮问答向导逻辑与卡片渲染。

use gpui_kit::component::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::{Answer, AskUserAnswer};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::PendingQuestion;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::takeovers::{TakeoversView, takeover_shell};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

impl TakeoversView {
    pub(crate) fn is_question_answered(&self, q_idx: usize) -> bool {
        self.selected_options
            .get(&q_idx)
            .is_some_and(|s| !s.is_empty())
            || self
                .custom_texts
                .get(&q_idx)
                .is_some_and(|s| !s.trim().is_empty())
    }

    pub(crate) fn switch_question_tab(
        &mut self,
        next_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_q_tab = next_idx;
        let saved = self
            .custom_texts
            .get(&next_idx)
            .cloned()
            .unwrap_or_default();
        self.question_custom_input
            .update(cx, |st, cx| st.set_value(saved, window, cx));
        cx.notify();
    }
    pub(crate) fn sync_question(
        &mut self,
        q: &PendingQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_question_id != q.id {
            self.active_question_id = q.id.clone();
            self.active_q_tab = 0;
            self.selected_options.clear();
            self.custom_texts.clear();
            self.question_custom_input
                .update(cx, |st, cx| st.set_value("", window, cx));
        }
    }

    pub(crate) fn submit_question(&mut self, pq: &PendingQuestion, cx: &mut Context<Self>) {
        let mut answers = Vec::with_capacity(pq.questions.len());
        for (idx, _q) in pq.questions.iter().enumerate() {
            let selected = self
                .selected_options
                .get(&idx)
                .map(|s| s.iter().copied().collect::<Vec<_>>())
                .unwrap_or_default();
            let custom = self
                .custom_texts
                .get(&idx)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            answers.push(Answer { selected, custom });
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let id = pq.id.clone();
        store_h.0.update(cx, |store, cx| {
            store.respond_question(id, AskUserAnswer { answers }, host.agent.clone(), cx);
        });
    }

    pub(crate) fn skip_question(&mut self, pq: &PendingQuestion, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
            return;
        };
        let empty = AskUserAnswer::empty(pq.questions.len());
        let id = pq.id.clone();
        store_h.0.update(cx, |store, cx| {
            store.respond_question(id, empty, host.agent.clone(), cx);
        });
    }

    /// 渲染多题分标签问答向导卡片。
    pub(crate) fn render_question(
        &mut self,
        pq: &PendingQuestion,
        window: &mut Window,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        self.sync_question(pq, window, cx);
        let q_len = pq.questions.len();
        let tab = self.active_q_tab.min(q_len.saturating_sub(1));
        let Some(cur_q) = pq.questions.get(tab).cloned() else {
            return div().into_any_element();
        };
        let multi = cur_q.multi_select;
        let selected_set = self.selected_options.get(&tab).cloned().unwrap_or_default();
        let all_answered = (0..q_len).all(|i| self.is_question_answered(i));
        let pq_submit = pq.clone();
        let pq_skip = pq.clone();
        let fill = t.fill;

        let header = if q_len > 1 {
            format!(
                "{} · {}",
                tr("question.title", cx),
                tr_vars(
                    "modal.question.progress",
                    &[
                        ("current", (tab + 1).to_string()),
                        ("total", q_len.to_string()),
                    ],
                    cx,
                )
            )
        } else {
            tr("question.title", cx)
        };

        takeover_shell(IconName::Info, header, t.accent, t)
            .when(q_len > 1, |el| {
                el.child(div().flex().flex_wrap().gap(px(6.0)).children(
                    pq.questions.iter().enumerate().map(|(idx, q)| {
                        let active = idx == tab;
                        let answered = self.is_question_answered(idx);
                        let label = if answered {
                            format!("✓ {}. {}", idx + 1, q.header)
                        } else {
                            format!("{}. {}", idx + 1, q.header)
                        };
                        pill_btn(
                            gpui_kit::SharedString::from(format!("q-tab-{idx}")),
                            label,
                            active,
                            t,
                        )
                        .when(answered && !active, |btn| {
                            btn.child(badge_pill(
                                tr("modal.question.answered", cx),
                                t.accent_soft,
                                t.accent,
                                t,
                            ))
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.switch_question_tab(idx, window, cx);
                            },
                        ))
                    }),
                ))
            })
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(t.fg)
                    .child(cur_q.question.clone()),
            )
            .child(div().flex().flex_col().gap(px(5.0)).children(
                cur_q.options.iter().enumerate().map(|(opt_idx, opt)| {
                    let checked = selected_set.contains(&opt_idx);
                    div()
                        .id(gpui_kit::SharedString::from(format!(
                            "q-opt-{tab}-{opt_idx}"
                        )))
                        .debug_selector(move || format!("q-opt-{tab}-{opt_idx}"))
                        .p(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .bg(if checked { t.accent_soft } else { t.surface_2 })
                        .border_1()
                        .border_color(if checked { t.accent } else { t.line })
                        .cursor_pointer()
                        .hover(move |s| s.bg(fill))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let set = this.selected_options.entry(tab).or_default();
                            if multi {
                                if !set.remove(&opt_idx) {
                                    set.insert(opt_idx);
                                }
                                cx.notify();
                            } else {
                                set.clear();
                                set.insert(opt_idx);
                                // 单选选中后自动跳到下一道未答题，若全部答完则留在当前页并解锁提交
                                let next_unanswered = (tab + 1..q_len)
                                    .chain(0..tab)
                                    .find(|&qi| !this.is_question_answered(qi));
                                if let Some(next_idx) = next_unanswered {
                                    this.switch_question_tab(next_idx, window, cx);
                                } else {
                                    cx.notify();
                                }
                            }
                        }))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(if checked { t.accent } else { t.fg })
                                .child(opt.label.clone()),
                        )
                        .when(!opt.description.is_empty(), |row| {
                            row.child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(opt.description.clone()),
                            )
                        })
                }),
            ))
            .child(Input::new(&self.question_custom_input))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        pill_btn("q-skip", tr("common.skip", cx), false, t).on_click(
                            cx.listener(move |this, _, _, cx| this.skip_question(&pq_skip, cx)),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(q_len > 1, |el| {
                                let can_prev = tab > 0;
                                let can_next = tab + 1 < q_len;
                                let prev_btn =
                                    pill_btn("q-prev", tr("modal.question.prev", cx), false, t);
                                let next_btn =
                                    pill_btn("q-next", tr("modal.question.next", cx), false, t);
                                el.child(if can_prev {
                                    prev_btn.on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_question_tab(tab - 1, window, cx);
                                    }))
                                } else {
                                    prev_btn.opacity(0.45).cursor_default()
                                })
                                .child(if can_next {
                                    next_btn.on_click(cx.listener(move |this, _, window, cx| {
                                        this.switch_question_tab(tab + 1, window, cx);
                                    }))
                                } else {
                                    next_btn.opacity(0.45).cursor_default()
                                })
                            })
                            .when(all_answered, |el| {
                                el.child(
                                    pill_btn("q-submit", tr("common.submit", cx), true, t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.submit_question(&pq_submit, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
