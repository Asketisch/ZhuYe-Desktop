//! 单轮消息渲染块（用户附件缩略图 / Thinking 折叠 / 工具活动分组，并重导出本轮改动卡）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Entity, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div,
    img, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::TurnStatus;

use crate::stores::types::{ToolCallStatus, UserAttachmentMeta};
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{ActivityEntry, GroupedTurnBlock};
use crate::ui::conversation::message_list::TurnActionHandlers;
use crate::ui::primitives::{badge_pill, mini_action_chip, named_debug_selector, status_dot, tr};
use crate::widgets::markdown::{ImageLightbox, LightboxImage};

// 保持 `conversation::message_rows` 原有重导出契约不变。
pub(crate) use crate::ui::conversation::activity_rows::{
    ActivityGroupRenderOpts, render_activity_group,
};
pub(crate) use crate::ui::conversation::turn_changes::{
    TurnChangesCardCtx, render_turn_changes_card,
};

/// 渲染右对齐用户文本消息气泡与悬浮操作（复制/编辑回溯）。
pub(crate) fn render_user_text_row(
    turn_id: &str,
    text: String,
    read_only: bool,
    handlers: &TurnActionHandlers,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let copy_txt = text.clone();
    let edit_tid = turn_id.to_string();
    let edit_cb = handlers.on_edit.clone();
    div()
        .w_full()
        .flex()
        .justify_end()
        .child(
            div()
                .max_w(px(620.0))
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(RADIUS_LG))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().text_size(px(t.fs_base)).text_color(t.fg).child(text))
                .when(!read_only, |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(4.0))
                            .child(mini_action_chip(
                                format!("copy-u-{turn_id}"),
                                tr("common.copy", cx),
                                t,
                                move |_, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_txt.clone(),
                                    ));
                                },
                            ))
                            .when_some(edit_cb, |b, cb| {
                                b.child(mini_action_chip(
                                    format!("edit-u-{turn_id}"),
                                    tr("common.edit", cx),
                                    t,
                                    move |w, cx| cb(edit_tid.clone(), w, cx),
                                ))
                            }),
                    )
                }),
        )
        .into_any_element()
}

/// 渲染用户消息附加的文件/技能/图片芯片与可点击放大图片缩略图。
pub(crate) fn render_user_attachments(
    turn_id: &str,
    attachments: &[UserAttachmentMeta],
    lightbox: &Entity<ImageLightbox>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let lb = lightbox.clone();
    let img_alt = tr("chat.message.imageAlt", cx);
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .children(attachments.iter().enumerate().map(|(idx, att)| {
            match att {
                UserAttachmentMeta::File { path, .. } => div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(RADIUS_XS))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.line)
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(Icon::new(IconName::File).size(px(11.0)).text_color(t.fg_3))
                    .child(path.rsplit(['/', '\\']).next().unwrap_or(path).to_string())
                    .into_any_element(),
                UserAttachmentMeta::Skill { name } => {
                    badge_pill(format!("/{name}"), t.accent_bg, t.accent, t)
                }
                UserAttachmentMeta::Image { src, .. } => {
                    render_image_attachment_tile(turn_id, idx, src, &lb, &img_alt, t)
                }
            }
        }))
        .into_any_element()
}

/// 渲染单个可点击在灯箱内放大的图片附件缩略图。
fn render_image_attachment_tile(
    turn_id: &str,
    idx: usize,
    src: &str,
    lightbox: &Entity<ImageLightbox>,
    alt: &str,
    t: &ZhuyeTheme,
) -> AnyElement {
    let src_click = src.to_string();
    let lb_click = lightbox.clone();
    let alt_click = alt.to_string();
    div()
        .id(gpui_kit::SharedString::from(format!(
            "att-img-{turn_id}-{idx}"
        )))
        .w(px(64.0))
        .h(px(64.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .overflow_hidden()
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            if let Ok((bytes, fmt)) = crate::widgets::decode_image_data_url(&src_click)
                && let Ok((img, w, h)) =
                    crate::widgets::decode_encoded_image_to_render_image(&bytes, fmt)
            {
                lb_click.update(cx, |v, cx| {
                    v.open(
                        LightboxImage {
                            alt: alt_click.clone().into(),
                            image: img,
                            width: w,
                            height: h,
                        },
                        None,
                        cx,
                    )
                });
            }
        })
        .child(
            img(src.to_string())
                .w_full()
                .h_full()
                .object_fit(ObjectFit::Cover),
        )
        .into_any_element()
}

/// Thinking 块渲染参数。
pub(crate) struct ThinkingRenderOpts<'a> {
    pub expanded: bool,
    pub streaming: bool,
    pub variant: zhuye_protocol::ThinkingDeltaKind,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub theme: &'a ZhuyeTheme,
}

/// 渲染 Thinking 可折叠推理块。
pub(crate) fn render_thinking_block<F>(
    id_key: String,
    text: &str,
    opts: ThinkingRenderOpts<'_>,
    cx: &App,
    on_toggle: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let (expanded, streaming, t) = (opts.expanded, opts.streaming, opts.theme);
    let elapsed = opts
        .started_at
        .zip(opts.ended_at)
        .filter(|(s, e)| e >= s)
        .map(|(s, e)| format!("{:.1}s", (e - s) as f64 / 1000.0));
    let header = if streaming {
        tr("chat.thinkingActive", cx)
    } else if let Some(sec) = elapsed {
        format!("{} · {sec}", tr("chat.thinking", cx))
    } else {
        tr("chat.thinking", cx)
    };
    let hover = t.fill;
    let think_dbg = format!("think-{id_key}");
    let body_dbg = format!("think-body-{id_key}");

    div()
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(if streaming { t.accent_line } else { t.line })
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui_kit::SharedString::from(think_dbg.clone()))
                .debug_selector(move || think_dbg.clone())
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(10.0))
                .py(px(5.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .child(
                    Icon::new(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(12.0))
                    .text_color(t.fg_4),
                )
                .when(streaming, |row| {
                    row.child(status_dot(
                        format!("think-dot-{id_key}"),
                        6.0,
                        t.accent,
                        true,
                    ))
                })
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(if streaming { t.accent } else { t.fg_3 })
                        .child(header),
                )
                .when_some(
                    match opts.variant {
                        zhuye_protocol::ThinkingDeltaKind::Summary => {
                            Some(tr("chat.thinkingKindSummary", cx))
                        }
                        zhuye_protocol::ThinkingDeltaKind::Raw => {
                            Some(tr("chat.thinkingKindRaw", cx))
                        }
                        zhuye_protocol::ThinkingDeltaKind::Unknown => None,
                    },
                    |row, label| row.child(badge_pill(label, t.surface_2, t.fg_4, t)),
                ),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .id(gpui_kit::SharedString::from(body_dbg.clone()))
                    .debug_selector(move || body_dbg.clone())
                    .px(px(12.0))
                    .pb(px(8.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(text.to_string()),
            )
        })
        .into_any_element()
}

/// 判断回合是否属于未正常完成状态（中断 / 达迭代上限 / 达 Token 预算 / 提前停止）。
pub(crate) fn is_incomplete_turn(is_aborted: bool, complete_status: Option<TurnStatus>) -> bool {
    is_aborted
        || matches!(
            complete_status,
            Some(TurnStatus::MaxIterations | TurnStatus::TokenBudgetExceeded | TurnStatus::Stopped)
        )
}

/// 渲染每轮末尾的交互操作芯片行（Fork / Rewind / Regenerate / Continue）。
pub(crate) fn render_turn_actions(
    turn_id: &str,
    is_last: bool,
    is_incomplete: bool,
    handlers: &TurnActionHandlers,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Div {
    let tid_fork = turn_id.to_string();
    let tid_rew = turn_id.to_string();
    let tid_regen = turn_id.to_string();
    let fork_cb = handlers.on_fork.clone();
    let rew_cb = handlers.on_rewind.clone();
    let regen_cb = handlers.on_regenerate.clone();
    let cont_cb = handlers.on_continue.clone();

    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .pt(px(2.0))
        .when_some(fork_cb, |row, cb| {
            row.child(mini_action_chip(
                format!("fork-{turn_id}"),
                tr("head.fork", cx),
                t,
                move |w, cx| cb(tid_fork.clone(), w, cx),
            ))
        })
        .when_some(rew_cb, |row, cb| {
            row.child(mini_action_chip(
                format!("rew-{turn_id}"),
                tr("chat.message.rewind", cx),
                t,
                move |w, cx| cb(tid_rew.clone(), w, cx),
            ))
        })
        .when_some(regen_cb, |row, cb| {
            row.child(mini_action_chip(
                format!("regen-{turn_id}"),
                tr("chat.message.regenerate", cx),
                t,
                move |w, cx| cb(tid_regen.clone(), w, cx),
            ))
        })
        .when(is_last && is_incomplete, |row| {
            row.when_some(cont_cb, |r, cb| {
                r.child(mini_action_chip(
                    "turn-continue".to_string(),
                    tr("chat.message.continue", cx),
                    t,
                    move |w, cx| cb(w, cx),
                ))
            })
        })
}

/// 判断块是否开启了一个新的主交互/回复阶段（用于决定早先 `ActivityGroup` 是否已结算）。
pub(crate) fn block_starts_new_phase(block: &GroupedTurnBlock) -> bool {
    match block {
        GroupedTurnBlock::UserAttachments { .. }
        | GroupedTurnBlock::UserText { .. }
        | GroupedTurnBlock::Thinking { .. }
        | GroupedTurnBlock::ActivityGroup { .. }
        | GroupedTurnBlock::QuestionCard { .. } => true,
        GroupedTurnBlock::AssistantMarkdown { text, .. } => !text.is_empty(),
        GroupedTurnBlock::SubagentNote { .. }
        | GroupedTurnBlock::SystemNote { .. }
        | GroupedTurnBlock::Error { .. }
        | GroupedTurnBlock::Compaction { .. }
        | GroupedTurnBlock::PlanDraft { .. } => false,
    }
}

/// 判断流式回合内是否已有活跃块正在展示「进行中」呼吸灯。
pub(crate) fn turn_has_active_indicator(
    blocks: &[GroupedTurnBlock],
    changes_empty: bool,
    is_streaming: bool,
) -> bool {
    if !is_streaming {
        return false;
    }
    blocks.iter().enumerate().any(|(idx, b)| match b {
        GroupedTurnBlock::Thinking { ended_at, .. } => ended_at.is_none(),
        GroupedTurnBlock::AssistantMarkdown {
            text, streaming, ..
        } => *streaming && !text.is_empty(),
        GroupedTurnBlock::ActivityGroup { entries, .. } => {
            let is_frontier =
                changes_empty && !blocks[idx + 1..].iter().any(block_starts_new_phase);
            let has_running = entries.iter().any(|e| match e {
                ActivityEntry::Tool(s) => s.status == ToolCallStatus::Running,
                ActivityEntry::Thinking(th) => th.ended_at.is_none(),
            });
            is_frontier || has_running
        }
        _ => false,
    })
}

/// 渲染流式回合尚无正在输出文本/工具时的底部「正在进行中…」呼吸提示行。
pub(crate) fn render_turn_in_progress_row(
    turn_id: &str,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let id = gpui_kit::ElementId::from(format!("turn-in-progress-{turn_id}"));
    let el = div()
        .id(id.clone())
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(2.0))
        .py(px(2.0))
        .text_size(px(t.fs_xs))
        .text_color(t.fg_3)
        .child(status_dot(
            format!("turn-in-progress-dot-{turn_id}"),
            6.0,
            t.accent,
            true,
        ))
        .child(tr("chat.inProgress", cx));
    named_debug_selector(el, &id)
}

/// 渲染回合未正常完成（中止 / 迭代上限 / Token 预算耗尽 / 提前停止）的显性告警条。
pub(crate) fn render_incomplete_turn_notice(
    turn_id: &str,
    is_aborted: bool,
    complete_status: Option<TurnStatus>,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hint_key = if is_aborted {
        "chat.turn.abortedHint"
    } else {
        match complete_status {
            Some(TurnStatus::MaxIterations) => "chat.turn.maxIterationsHint",
            Some(TurnStatus::TokenBudgetExceeded) => "chat.turn.tokenBudgetHint",
            Some(TurnStatus::Stopped) => "chat.turn.stoppedHint",
            _ => "chat.turn.abortedHint",
        }
    };
    let id = gpui_kit::ElementId::from(format!("turn-aborted-notice-{turn_id}"));
    let el = div()
        .id(id.clone())
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(RADIUS_SM))
        .bg(t.warn_bg)
        .border_1()
        .border_color(t.warn)
        .text_size(px(t.fs_xs))
        .text_color(t.warn)
        .child(
            Icon::new(IconName::TriangleAlert)
                .size(px(12.0))
                .text_color(t.warn),
        )
        .child(tr(hint_key, cx));
    named_debug_selector(el, &id)
}

#[cfg(test)]
mod incomplete_tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::theme::ThemeState;

    #[gpui_kit::test]
    fn incomplete_turn_detection_and_notice_cover_all_non_success_statuses(
        cx: &mut TestAppContext,
    ) {
        assert!(!is_incomplete_turn(false, None));
        assert!(!is_incomplete_turn(false, Some(TurnStatus::Success)));
        assert!(is_incomplete_turn(true, None));
        assert!(is_incomplete_turn(false, Some(TurnStatus::MaxIterations)));
        assert!(is_incomplete_turn(
            false,
            Some(TurnStatus::TokenBudgetExceeded)
        ));
        assert!(is_incomplete_turn(false, Some(TurnStatus::Stopped)));

        cx.update(|cx| {
            let t = ThemeState::current(cx);
            let _ = render_incomplete_turn_notice(
                "t-iter",
                false,
                Some(TurnStatus::MaxIterations),
                &t,
                cx,
            );
            let _ = render_incomplete_turn_notice(
                "t-tok",
                false,
                Some(TurnStatus::TokenBudgetExceeded),
                &t,
                cx,
            );
            let _ =
                render_incomplete_turn_notice("t-stop", false, Some(TurnStatus::Stopped), &t, cx);
            let _ = render_incomplete_turn_notice("t-abort", true, None, &t, cx);
        });
    }
}
