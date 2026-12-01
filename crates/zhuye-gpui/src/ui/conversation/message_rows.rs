//! 单轮消息渲染块（用户附件缩略图 / Thinking 折叠 / 工具活动分组，并重导出本轮改动卡）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, img,
    prelude::FluentBuilder as _, px,
};

use crate::stores::types::{ToolCallStatus, UserAttachmentMeta};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::ActivityStep;
use crate::ui::conversation::message_list::TurnActionHandlers;
use crate::ui::primitives::{badge_pill, mini_action_chip, tr, tr_vars};
use crate::widgets::markdown::{ImageLightbox, LightboxImage};

// 保持 `conversation::message_rows` 原有重导出契约不变。
pub(crate) use crate::ui::conversation::turn_changes::{
    TurnChangesCardCtx, render_turn_changes_card,
};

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
                    let src_click = src.clone();
                    let lb_click = lb.clone();
                    let alt_click = img_alt.clone();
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
                            if let Ok((bytes, fmt)) =
                                crate::widgets::decode_image_data_url(&src_click)
                                && let Ok((img, w, h)) =
                                    crate::widgets::decode_encoded_image_to_render_image(
                                        &bytes, fmt,
                                    )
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
                            img(src.clone())
                                .w_full()
                                .h_full()
                                .object_fit(ObjectFit::Cover),
                        )
                        .into_any_element()
                }
            }
        }))
        .into_any_element()
}

/// Thinking 块渲染参数。
pub(crate) struct ThinkingRenderOpts<'a> {
    pub expanded: bool,
    pub streaming: bool,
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

    div()
        .rounded(px(RADIUS_SM))
        .bg(t.surface)
        .border_1()
        .border_color(if streaming { t.accent_line } else { t.line })
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui_kit::SharedString::from(format!("think-{id_key}")))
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
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(if streaming { t.accent } else { t.fg_3 })
                        .child(header),
                ),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .px(px(12.0))
                    .pb(px(8.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(text.to_string()),
            )
        })
        .into_any_element()
}

/// 渲染折叠的连续工具调用分组（运行状态 + 参数摘要 + 输出展开）。
pub(crate) fn render_activity_group<F>(
    group_key: String,
    steps: &[ActivityStep],
    expanded: bool,
    t: &ZhuyeTheme,
    cx: &App,
    on_toggle: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    let running = steps.iter().any(|s| s.status == ToolCallStatus::Running);
    let errors = steps.iter().filter(|s| s.is_error).count();
    let names_preview: String = steps
        .iter()
        .take(3)
        .map(|s| s.tool_name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let base_summary = tr_vars(
        "chat.activityGroup.toolsList",
        &[("count", steps.len().to_string()), ("names", names_preview)],
        cx,
    );
    let summary = if steps.len() > 3 {
        format!("{base_summary} (+{})", steps.len() - 3)
    } else {
        base_summary
    };
    let hover = t.fill;

    div()
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(if errors > 0 {
            t.danger.opacity(0.45)
        } else if running {
            t.accent_line
        } else {
            t.line
        })
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui_kit::SharedString::from(format!("act-{group_key}")))
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.0))
                            .text_color(t.fg_4),
                        )
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded(px(99.0))
                                .bg(if errors > 0 {
                                    t.danger
                                } else if running {
                                    t.accent
                                } else {
                                    t.ok
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg_2)
                                .child(summary),
                        ),
                )
                .when(errors > 0, |this| {
                    this.child(badge_pill(
                        format!("{errors} err"),
                        t.danger_bg,
                        t.danger,
                        t,
                    ))
                }),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .px(px(10.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(steps.iter().map(|step| render_activity_step(step, t))),
            )
        })
        .into_any_element()
}

fn render_activity_step(step: &ActivityStep, t: &ZhuyeTheme) -> gpui_kit::Div {
    let status_color = match step.status {
        ToolCallStatus::Running => t.accent,
        ToolCallStatus::Done if !step.is_error => t.ok,
        _ => t.danger,
    };
    let preview_out = step.output_text.as_deref().map(|txt| {
        if txt.chars().count() > 360 {
            let head: String = txt.chars().take(360).collect();
            format!("{head}…")
        } else {
            txt.to_string()
        }
    });
    div()
        .p(px(7.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded(px(99.0))
                                .bg(status_color),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(step.tool_name.clone()),
                        ),
                )
                .when_some(step.elapsed_ms, |el, ms| {
                    el.child(
                        div()
                            .text_size(px(t.fs_xs - 1.0))
                            .text_color(t.fg_4)
                            .child(format!("{ms}ms")),
                    )
                }),
        )
        .when(!step.args_summary.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(step.args_summary.clone()),
            )
        })
        .when_some(preview_out, |el, out| {
            el.child(
                div()
                    .p(px(6.0))
                    .rounded(px(RADIUS_XS))
                    .bg(t.bg)
                    .text_size(px(t.fs_xs))
                    .text_color(if step.is_error { t.danger } else { t.fg_2 })
                    .child(out),
            )
        })
}

/// 渲染每轮末尾的交互操作芯片行（Fork / Rewind / Regenerate / Continue）。
pub(crate) fn render_turn_actions(
    turn_id: &str,
    is_last: bool,
    is_aborted: bool,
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
        .when(is_last && is_aborted, |row| {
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
