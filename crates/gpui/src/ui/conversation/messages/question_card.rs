//! 会话消息流内的只读历史问题选项卡组件（支持多题页签切换、选项高亮与自定义回答展示）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_protocol::{Answer, AskUserAnswer, Question};

use crate::stores::aux_types::QuestionCardStatus;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::GroupedTurnBlock;
use crate::ui::primitives::{badge_pill, named_debug_selector, pill_btn, tr};

/// 历史问题选项卡渲染上下文。
pub(crate) struct QuestionCardViewProps<'a> {
    pub call_id: &'a str,
    pub questions: &'a [Question],
    pub status: QuestionCardStatus,
    pub answers: Option<&'a AskUserAnswer>,
    pub error_message: Option<&'a str>,
    pub elapsed_ms: Option<u64>,
    pub active_tab: usize,
    pub theme: &'a ZhuyeTheme,
}

fn question_status_badge(
    status: QuestionCardStatus,
    t: &ZhuyeTheme,
    cx: &App,
) -> (String, gpui_kit::Hsla, gpui_kit::Hsla) {
    match status {
        QuestionCardStatus::Pending => (tr("question.status.pending", cx), t.accent_bg, t.accent),
        QuestionCardStatus::Answered => (tr("question.status.answered", cx), t.ok_bg, t.ok),
        QuestionCardStatus::Skipped => (tr("question.status.skipped", cx), t.fill, t.fg_3),
        QuestionCardStatus::TimedOut => (tr("question.status.timedOut", cx), t.warn_bg, t.warn),
        QuestionCardStatus::Cancelled => {
            (tr("question.status.cancelled", cx), t.danger_bg, t.danger)
        }
    }
}

fn question_has_answer(ans: Option<&Answer>) -> bool {
    ans.is_some_and(|a| {
        !a.selected.is_empty()
            || a.custom
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty())
    })
}

fn format_elapsed(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// 在对话消息流内渲染只读历史问题选项卡（多题可点击切换页签查看历史答案）。
pub(crate) fn render_history_question_card<F>(
    props: QuestionCardViewProps<'_>,
    cx: &App,
    on_tab: F,
) -> AnyElement
where
    F: Fn(usize, &mut gpui_kit::Window, &mut App) + Clone + 'static,
{
    let t = props.theme;
    let call_id = props.call_id;
    let card_id = ElementId::from(SharedString::from(format!("q-hist-card-{call_id}")));
    let (status_label, status_bg, status_fg) = question_status_badge(props.status, t, cx);
    let q_len = props.questions.len();
    let tab = if q_len == 0 {
        0
    } else {
        props.active_tab.min(q_len - 1)
    };
    let active_ans = props.answers.and_then(|a| a.answers.get(tab));

    let header_row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    Icon::new(IconName::Info)
                        .size(px(14.0))
                        .text_color(t.accent),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(tr("question.historyTitle", cx)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .when_some(props.elapsed_ms.filter(|ms| *ms > 0), |row, ms| {
                    row.child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(format_elapsed(ms)),
                    )
                })
                .child(named_debug_selector(
                    div()
                        .id(SharedString::from(format!("q-hist-status-{call_id}")))
                        .child(badge_pill(status_label, status_bg, status_fg, t)),
                    &ElementId::from(SharedString::from(format!("q-hist-status-{call_id}"))),
                )),
        );

    let tabs_bar = (q_len > 1).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(props.questions.iter().enumerate().map(|(idx, q)| {
                let active = idx == tab;
                let answered = question_has_answer(props.answers.and_then(|a| a.answers.get(idx)));
                let label = if answered {
                    format!("✓ {}. {}", idx + 1, q.header)
                } else {
                    format!("{}. {}", idx + 1, q.header)
                };
                let tab_id =
                    ElementId::from(SharedString::from(format!("q-hist-tab-{call_id}-{idx}")));
                let cb = on_tab.clone();
                named_debug_selector(
                    pill_btn(
                        SharedString::from(format!("q-hist-tab-btn-{call_id}-{idx}")),
                        label,
                        active,
                        t,
                    )
                    .on_click(move |_, w, cx| cb(idx, w, cx)),
                    &tab_id,
                )
            }))
    });

    let active_body = props.questions.get(tab).map(|cur_q| {
        let selected = active_ans.map(|a| a.selected.as_slice()).unwrap_or(&[]);
        let custom_text = active_ans
            .and_then(|a| a.custom.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(t.fg)
                    .child(cur_q.question.clone()),
            )
            .child(div().flex().flex_col().gap(px(5.0)).children(
                cur_q.options.iter().enumerate().map(|(opt_idx, opt)| {
                    let is_selected = selected.contains(&opt_idx);
                    let opt_id = ElementId::from(SharedString::from(format!(
                        "q-hist-opt-{call_id}-{tab}-{opt_idx}"
                    )));
                    let row = div()
                        .id(SharedString::from(format!(
                            "q-hist-opt-inner-{call_id}-{tab}-{opt_idx}"
                        )))
                        .px(px(9.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_SM))
                        .bg(if is_selected {
                            t.accent_soft
                        } else {
                            t.surface_2
                        })
                        .border_1()
                        .border_color(if is_selected { t.accent_line } else { t.line })
                        .flex()
                        .items_start()
                        .gap(px(7.0))
                        .child(div().pt(px(2.0)).flex_shrink_0().child(if is_selected {
                            Icon::new(IconName::Check)
                                .size(px(12.0))
                                .text_color(t.accent)
                                .into_any_element()
                        } else {
                            div()
                                .w(px(12.0))
                                .h(px(12.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(t.line_2)
                                .into_any_element()
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(if is_selected {
                                            gpui_kit::FontWeight::SEMIBOLD
                                        } else {
                                            gpui_kit::FontWeight::NORMAL
                                        })
                                        .text_color(if is_selected { t.accent } else { t.fg_2 })
                                        .child(opt.label.clone()),
                                )
                                .when(!opt.description.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(if is_selected { t.fg_2 } else { t.fg_3 })
                                            .child(opt.description.clone()),
                                    )
                                }),
                        );
                    named_debug_selector(row, &opt_id)
                }),
            ))
            .when_some(custom_text, |col, txt| {
                col.child(
                    div()
                        .px(px(9.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(t.accent_line)
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .child(tr("question.customAnswerLabel", cx)),
                        )
                        .child(div().text_size(px(t.fs_sm)).text_color(t.fg).child(txt)),
                )
            })
    });

    let err_banner = props
        .error_message
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|msg| {
            div()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_XS))
                .bg(t.surface_2)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(msg.to_string())
        });

    named_debug_selector(
        div()
            .id(card_id.clone())
            .w_full()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(header_row)
            .when_some(tabs_bar, |el, bar| el.child(bar))
            .when_some(active_body, |el, body| el.child(body))
            .when_some(err_banner, |el, err| el.child(err)),
        &card_id,
    )
    .into_any_element()
}

/// 从 `GroupedTurnBlock::QuestionCard` 直接渲染只读历史问答卡片。
pub(crate) fn render_history_question_card_for_block<F>(
    block: &GroupedTurnBlock,
    active_tab: usize,
    theme: &ZhuyeTheme,
    cx: &App,
    on_select_tab: F,
) -> AnyElement
where
    F: Fn(usize, &mut Window, &mut App) + Clone + 'static,
{
    let GroupedTurnBlock::QuestionCard {
        call_id,
        questions,
        status,
        answers,
        error_message,
        elapsed_ms,
    } = block
    else {
        return div().into_any_element();
    };
    render_history_question_card(
        QuestionCardViewProps {
            call_id,
            questions,
            status: *status,
            answers: answers.as_ref(),
            error_message: error_message.as_deref(),
            elapsed_ms: *elapsed_ms,
            active_tab,
            theme,
        },
        cx,
        on_select_tab,
    )
}
