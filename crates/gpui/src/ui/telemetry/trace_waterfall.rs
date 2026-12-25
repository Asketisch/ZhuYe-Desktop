//! Trace 瀑布图与火焰图视图（洁净室复刻 affectUI Pro Trace Waterfall / Agent Flame Graph）。
//!
//! 直接消费 `TraceCall` 与 `TraceSpan` 既有遥测字段，按会话起点归一化绘制时间横条，
//! 自动高亮最慢调用（Slowest）并区分主回合、子代理、压缩与目标校验来源。

use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement as _, Styled, div,
    prelude::FluentBuilder as _, px, relative,
};
use zhuye_desktop_host::services::telemetry::{TraceCall, TraceSpan};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::motion::{format_ticker_int, format_ticker_ms, format_ticker_tokens};
use crate::ui::primitives::{badge_pill, tr};

/// 单条 LLM 调用在会话时间轴上的归一化位置。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WaterfallCallBar {
    pub index: usize,
    pub offset_ratio: f32,
    pub width_ratio: f32,
    pub is_slowest: bool,
}

/// 瀑布图顶部汇总指标。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WaterfallSummary {
    pub total_calls: usize,
    pub total_duration_ms: u64,
    pub span_window_ms: u64,
    pub total_tokens: u64,
    pub slowest_index: Option<usize>,
    pub slowest_ms: u64,
}

/// 根据 `TraceCall` 时间戳与耗时计算会话窗口摘要与每条横条的相对偏移/宽度比例。
pub(crate) fn compute_call_waterfall(
    calls: &[TraceCall],
) -> (WaterfallSummary, Vec<WaterfallCallBar>) {
    if calls.is_empty() {
        return (WaterfallSummary::default(), Vec::new());
    }
    let min_start = calls
        .iter()
        .map(|c| c.started_at.timestamp_millis())
        .min()
        .unwrap_or(0);
    let max_end = calls
        .iter()
        .map(|c| {
            let s = c.started_at.timestamp_millis();
            let e = c.completed_at.timestamp_millis();
            let dur = c.duration_ms.min(i64::MAX as u64) as i64;
            e.max(s.saturating_add(dur))
        })
        .max()
        .unwrap_or_else(|| min_start.saturating_add(1));
    let window_ms = max_end.saturating_sub(min_start).max(1) as u64;
    let total_duration_ms: u64 = calls
        .iter()
        .fold(0u64, |acc, c| acc.saturating_add(c.duration_ms));
    let total_tokens: u64 = calls
        .iter()
        .fold(0u64, |acc, c| acc.saturating_add(c.usage.total_tokens));
    let slowest = calls
        .iter()
        .enumerate()
        .max_by_key(|(_, c)| c.duration_ms)
        .map(|(i, c)| (i, c.duration_ms));

    let bars = calls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let start_off = c
                .started_at
                .timestamp_millis()
                .saturating_sub(min_start)
                .max(0) as f32;
            let offset_ratio = (start_off / window_ms as f32).clamp(0.0, 0.98);
            let raw_width = (c.duration_ms as f32 / window_ms as f32).max(0.025);
            let width_ratio = raw_width.min((1.0 - offset_ratio).max(0.02));
            WaterfallCallBar {
                index: i,
                offset_ratio,
                width_ratio,
                is_slowest: slowest.is_some_and(|(si, _)| si == i) && calls.len() > 1,
            }
        })
        .collect();

    let summary = WaterfallSummary {
        total_calls: calls.len(),
        total_duration_ms,
        span_window_ms: window_ms,
        total_tokens,
        slowest_index: slowest.map(|(i, _)| i),
        slowest_ms: slowest.map_or(0, |(_, ms)| ms),
    };
    (summary, bars)
}

fn source_color(source: &str, t: &ZhuyeTheme) -> Hsla {
    match source {
        "subagent" => t.warn,
        "compact" => t.ok,
        "goal_verification" => t.accent_hover,
        _ => t.accent,
    }
}

/// 渲染顶部 KPI 概览条（调用数、总耗时、时间跨度、总 Token 与最慢耗时）。
pub(crate) fn render_waterfall_summary(
    summary: &WaterfallSummary,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let tiles = [
        (
            tr("trace.wf.calls", cx),
            format_ticker_int(summary.total_calls as u64),
            t.fg,
        ),
        (
            tr("trace.wf.totalDuration", cx),
            format_ticker_ms(summary.total_duration_ms),
            t.accent,
        ),
        (
            tr("trace.wf.totalTokens", cx),
            format_ticker_tokens(summary.total_tokens),
            t.fg,
        ),
        (
            tr("trace.wf.slowest", cx),
            format_ticker_ms(summary.slowest_ms),
            t.warn,
        ),
    ];
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .children(tiles.into_iter().map(|(label, val, fg)| {
            div()
                .flex_1()
                .min_w(px(108.0))
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs - 1.0))
                        .text_color(t.fg_3)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(t.fs_md))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(fg)
                        .child(val),
                )
        }))
        .into_any_element()
}

/// 渲染 LLM 调用瀑布图（左侧模型与来源标签 + 右侧归一化时间条与最慢高亮徽章）。
pub(crate) fn render_calls_waterfall(calls: &[TraceCall], t: &ZhuyeTheme, cx: &App) -> AnyElement {
    let (summary, bars) = compute_call_waterfall(calls);
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_waterfall_summary(&summary, t, cx))
        .child(
            div()
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(t.line)
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(t.fs_xs - 1.0))
                        .text_color(t.fg_4)
                        .child("0ms")
                        .child(format_ticker_ms(summary.span_window_ms / 2))
                        .child(format_ticker_ms(summary.span_window_ms)),
                )
                .children(bars.into_iter().map(|bar| {
                    let call = &calls[bar.index];
                    let color = if bar.is_slowest {
                        t.warn
                    } else {
                        source_color(&call.query_source, t)
                    };
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .border_b_1()
                        .border_color(t.line.opacity(0.55))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .w(px(184.0))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(t.fs_xs))
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .text_color(t.fg)
                                                .child(format!(
                                                    "#{} {}",
                                                    bar.index + 1,
                                                    call.model.model_id
                                                )),
                                        )
                                        .when(bar.is_slowest, |r| {
                                            r.child(div().flex_shrink_0().child(badge_pill(
                                                tr("trace.wf.slowestBadge", cx),
                                                t.warn_bg,
                                                t.warn,
                                                t,
                                            )))
                                        }),
                                )
                                .child(
                                    div().text_size(px(t.fs_xs - 1.5)).text_color(t.fg_3).child(
                                        format!(
                                            "{} · {} tok",
                                            call.query_source,
                                            format_ticker_tokens(call.usage.total_tokens)
                                        ),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .h(px(18.0))
                                .rounded(px(RADIUS_XS))
                                .bg(t.bg_2)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(2.0))
                                        .bottom(px(2.0))
                                        .left(relative(bar.offset_ratio))
                                        .w(relative(bar.width_ratio))
                                        .rounded(px(RADIUS_XS))
                                        .bg(color.opacity(if bar.is_slowest {
                                            0.88
                                        } else {
                                            0.72
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .w(px(58.0))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(if bar.is_slowest { t.warn } else { t.fg_2 })
                                .child(format_ticker_ms(call.duration_ms)),
                        )
                })),
        )
        .into_any_element()
}

/// 渲染 Span 火焰/比例耗时条视图（按 `depth` 缩进并按最大耗时归一化条宽）。
pub(crate) fn render_spans_waterfall(spans: &[TraceSpan], t: &ZhuyeTheme) -> AnyElement {
    let max_ms = spans
        .iter()
        .filter_map(|s| s.duration_ms)
        .max()
        .unwrap_or(1)
        .max(1);
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .children(spans.iter().take(120).map(|sp| {
            let indent = (sp.depth.min(6) as f32) * 14.0;
            let dur = sp.duration_ms.unwrap_or(0);
            let width_ratio = if sp.duration_ms.is_some() {
                (dur as f32 / max_ms as f32).clamp(0.03, 1.0)
            } else {
                0.0
            };
            let is_failed = sp.status.as_deref() == Some("failed");
            let bar_color = if is_failed {
                t.danger
            } else if sp.event.contains("model") {
                t.accent
            } else if sp.event.contains("tool") {
                t.ok
            } else {
                t.warn
            };
            div()
                .pl(px(10.0 + indent))
                .pr(px(10.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .border_1()
                .border_color(if is_failed {
                    t.danger.opacity(0.45)
                } else {
                    t.line
                })
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(210.0))
                        .flex_shrink_0()
                        .truncate()
                        .text_size(px(t.fs_xs))
                        .text_color(if is_failed { t.danger } else { t.fg })
                        .child(sp.event.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(10.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.bg_2)
                        .overflow_hidden()
                        .when(width_ratio > 0.0, |track| {
                            track.child(
                                div()
                                    .h_full()
                                    .w(relative(width_ratio))
                                    .rounded(px(RADIUS_XS))
                                    .bg(bar_color.opacity(0.8)),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .text_size(px(t.fs_xs - 1.0))
                        .text_color(if is_failed { t.danger } else { t.fg_3 })
                        .child(
                            sp.duration_ms
                                .map(format_ticker_ms)
                                .unwrap_or_else(|| sp.status.clone().unwrap_or_default()),
                        ),
                )
        }))
        .into_any_element()
}

pub(crate) use super::trace_list::{render_calls_list, render_mode_toggle, render_spans_list};

#[cfg(test)]
#[path = "trace_waterfall_tests.rs"]
mod tests;
