//! 二级默认折叠的活动聚合容器（混合工具执行 + 推理思考）：
//! 运行态外层展示当前正在执行的工作并附呼吸指示灯，展开后所有子条目默认各自折叠。

use std::collections::HashSet;

use crate::widgets::browser::live_preview::BrowserLivePreviewView;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::stores::types::ToolCallStatus;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{ActivityEntry, ActivityStep};
use crate::ui::conversation::activity_summary::{compact_args_preview, format_activity_summary};
use crate::ui::conversation::message_rows::{ThinkingRenderOpts, render_thinking_block};
use crate::ui::primitives::{badge_pill, status_dot};

/// 活动聚合组渲染上下文参数。
pub(crate) struct ActivityGroupRenderOpts<'a> {
    pub expanded_keys: &'a HashSet<String>,
    pub turn_streaming: bool,
    pub theme: &'a ZhuyeTheme,
    pub browser_preview: Option<&'a Entity<BrowserLivePreviewView>>,
}

/// 渲染外层可折叠活动聚合区（运行态外层展示当前执行工作，展开后内部思考块与工具步各自保持默认折叠）。
pub(crate) fn render_activity_group<F>(
    group_key: String,
    entries: &[ActivityEntry],
    opts: ActivityGroupRenderOpts<'_>,
    cx: &App,
    on_toggle_key: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let t = opts.theme;
    let outer_expanded = opts.expanded_keys.contains(&group_key);
    let info = format_activity_summary(entries, opts.turn_streaming, cx);
    let (errors, running) = (info.errors, info.running);
    let dot_color = if errors > 0 {
        t.danger
    } else if running {
        t.accent
    } else {
        t.ok
    };
    let hover = t.fill;
    let has_running_browser = running
        && entries.iter().any(|e| {
            matches!(
                e,
                ActivityEntry::Tool(step)
                    if step.status == ToolCallStatus::Running
                        && (step.tool_name.starts_with("browser_") || step.tool_name.contains("browser"))
            )
        });
    let chat_browser_preview = has_running_browser
        .then(|| {
            opts.browser_preview
                .map(|ent| ent.clone().into_any_element())
                .or_else(|| {
                    crate::widgets::browser::live_preview::render_browser_live_preview_card(
                        "chat-act", 148.0, t, cx,
                    )
                })
        })
        .flatten();
    let outer_id = format!("act-{group_key}");
    let outer_dbg = outer_id.clone();
    let toggle_outer = on_toggle_key.clone();
    let outer_key_click = group_key.clone();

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
                .id(SharedString::from(outer_id))
                .debug_selector(move || outer_dbg.clone())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| {
                    toggle_outer(outer_key_click.clone(), window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Icon::new(if outer_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.0))
                            .text_color(t.fg_4),
                        )
                        .child(crate::ui::motion::thinking_loader_spinner(
                            format!("act-dot-{group_key}"),
                            13.0,
                            dot_color,
                            t.ok,
                            running,
                            errors > 0,
                        ))
                        .when(running, |row| {
                            row.child(crate::ui::motion::pixel_twinkle_mark(
                                format!("act-tw-{group_key}"),
                                2.4,
                                1.2,
                                t.accent,
                                true,
                            ))
                        })
                        .child(crate::ui::motion::thinking_phase_label(
                            format!("act-lbl-{group_key}"),
                            info.label,
                            running,
                            t,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .when(errors > 0, |this| {
                            this.child(badge_pill(
                                format!("{errors} err"),
                                t.danger_bg,
                                t.danger,
                                t,
                            ))
                        })
                        .when(info.total > 1, |this| {
                            let badge = if running {
                                format!("{}/{}", info.completed, info.total)
                            } else {
                                info.total.to_string()
                            };
                            this.child(
                                div()
                                    .text_size(px(t.fs_xs - 1.0))
                                    .text_color(if running { t.accent } else { t.fg_4 })
                                    .child(badge),
                            )
                        }),
                ),
        )
        .when(outer_expanded, |this| {
            // 唯一单条工具调用展开时直接展示参数与输出，避免无意义套娃；
            // 多命令/多思考/混合组展开后，所有子条目一律保持折叠。
            if let [ActivityEntry::Tool(only)] = entries {
                return this.child(div().px(px(10.0)).pb(px(8.0)).child(render_tool_step_body(
                    format!("{group_key}:step:0"),
                    only,
                    t,
                    cx,
                )));
            }

            let inner_rows = entries.iter().enumerate().map(|(idx, entry)| match entry {
                ActivityEntry::Thinking(th) => {
                    let key = format!("{group_key}:think:{}", th.index);
                    let inner_expanded = opts.expanded_keys.contains(&key);
                    let key_click = key.clone();
                    let cb = on_toggle_key.clone();
                    render_thinking_block(
                        key,
                        &th.text,
                        ThinkingRenderOpts {
                            expanded: inner_expanded,
                            streaming: opts.turn_streaming && th.ended_at.is_none(),
                            variant: th.variant,
                            started_at: th.started_at,
                            ended_at: th.ended_at,
                            theme: t,
                        },
                        cx,
                        move |window, cx| cb(key_click.clone(), window, cx),
                    )
                }
                ActivityEntry::Tool(step) => {
                    let step_key = format!("{group_key}:step:{idx}");
                    let step_expanded = opts.expanded_keys.contains(&step_key);
                    render_collapsible_tool_step(
                        step_key,
                        step,
                        step_expanded,
                        t,
                        cx,
                        on_toggle_key.clone(),
                    )
                }
            });

            this.child(
                div()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(inner_rows),
            )
        })
        .when_some(chat_browser_preview, |this, card| {
            this.child(div().px(px(10.0)).pb(px(8.0)).child(card))
        })
        .into_any_element()
}

fn render_collapsible_tool_step<F>(
    step_key: String,
    step: &ActivityStep,
    expanded: bool,
    t: &ZhuyeTheme,
    cx: &App,
    on_toggle_key: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let step_running = step.status == ToolCallStatus::Running;
    let status_color = match step.status {
        ToolCallStatus::Running => t.accent,
        ToolCallStatus::Done if !step.is_error => t.ok,
        _ => t.danger,
    };
    let compact_args = compact_args_preview(&step.args_summary);
    let hover = t.fill;
    let header_id = format!("act-step-{step_key}");
    let header_dbg = header_id.clone();
    let dot_id = format!("act-step-dot-{step_key}");
    let toggle_key = step_key.clone();

    div()
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(if step.is_error {
            t.danger.opacity(0.45)
        } else if step_running {
            t.accent_line
        } else {
            t.line
        })
        .flex()
        .flex_col()
        .child(
            div()
                .id(SharedString::from(header_id))
                .debug_selector(move || header_dbg.clone())
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(5.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| {
                    on_toggle_key(toggle_key.clone(), window, cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(11.0))
                            .text_color(t.fg_4),
                        )
                        .child(status_dot(dot_id, 5.0, status_color, step_running))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .flex_shrink_0()
                                .child(step.tool_name.clone()),
                        )
                        .when(!compact_args.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(compact_args),
                            )
                        }),
                )
                .when_some(step.elapsed_ms, |el, ms| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(t.fs_xs - 1.0))
                            .text_color(t.fg_4)
                            .child(format!("{ms}ms")),
                    )
                }),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .px(px(8.0))
                    .pb(px(7.0))
                    .child(render_tool_step_body(step_key, step, t, cx)),
            )
        })
        .into_any_element()
}

fn render_tool_step_body(
    step_key: String,
    step: &ActivityStep,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let preview_out = step.output_text.as_deref().map(|txt| {
        if txt.chars().count() > 360 {
            let head: String = txt.chars().take(360).collect();
            format!("{head}…")
        } else {
            txt.to_string()
        }
    });
    let body_dbg = format!("act-step-body-{step_key}");
    let tool_hints = crate::stores::PluginUiStore::handle(cx)
        .map(|h| h.read(cx).ui_hints_for_slot("tool_result_card"))
        .unwrap_or_default();

    div()
        .id(SharedString::from(body_dbg.clone()))
        .debug_selector(move || body_dbg.clone())
        .flex()
        .flex_col()
        .gap(px(4.0))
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
        .when_some(step.child_id.clone(), |el, cid| {
            let parent_sid = crate::ui::nav::NavController::try_active_session_id(cx);
            el.when_some(parent_sid, |el, pid| {
                let bid = format!("act-step-sub-{step_key}");
                let label = crate::ui::primitives::tr("agents.tab.subagents", cx);
                el.child(
                    div().pt(px(2.0)).child(
                        crate::ui::primitives::pill_btn(bid, label, false, t).on_click(
                            move |_, _, cx| {
                                crate::ui::nav::NavController::open_sub_session(
                                    pid.clone(),
                                    cid.clone(),
                                    cx,
                                );
                            },
                        ),
                    ),
                )
            })
        })
        .when(!tool_hints.is_empty(), |el| {
            let tool_name = step.tool_name.clone();
            el.child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .children(tool_hints.into_iter().enumerate().map(|(idx, h)| {
                        let cmd_opt = h.command.clone();
                        let tn = tool_name.clone();
                        let bid = format!("act-step-uh-{step_key}-{idx}");
                        div()
                            .id(SharedString::from(bid))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.fill)
                            .text_size(px(t.fs_xs - 1.0))
                            .text_color(t.fg_2)
                            .cursor_pointer()
                            .on_click(move |_, _, cx| {
                                let prefill = match &cmd_opt {
                                    Some(cmd) => format!("{cmd} {tn}"),
                                    None => format!("@{tn} "),
                                };
                                crate::ui::nav::NavController::open_chat_with_prefill(prefill, cx);
                            })
                            .child(h.label)
                    })),
            )
        })
}
