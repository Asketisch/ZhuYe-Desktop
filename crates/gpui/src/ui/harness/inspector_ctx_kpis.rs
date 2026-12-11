//! 检查器「上下文窗口」顶部双栏 KPI（已用上下文 + 提示词缓存）与压缩摘要行。

use gpui_kit::{
    App, Context, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, prelude::FluentBuilder as _, px,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{
    CtxCountState, CtxHealth, CtxWindowData, fmt_k, health_of, hit_pct_str, pct_round,
};
use crate::stores::types::CompactionStats;
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::{context_ring, format_number, tr, tr_vars};

/// 渲染顶部两栏 KPI：左侧「已用上下文 + 健康度 + 环形仪表」，右侧「提示词缓存 + 命中进度条」。
pub(super) fn render_top_kpis(
    data: &CtxWindowData,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &App,
) -> gpui_kit::Div {
    let win = data.window_tokens;
    let fill_ratio = if win > 0 {
        (data.used_tokens as f64 / win as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fill_pct_f32 = (fill_ratio * 100.0) as f32;
    let fill_pct = pct_round(fill_ratio);
    let (h_label, h_bg, h_fg) = match health_of(fill_ratio) {
        CtxHealth::Ok => (tr("contextWindow.health.ok", cx), pal.ok_bg, pal.ok),
        CtxHealth::Warn => (tr("contextWindow.health.warn", cx), pal.warn_bg, pal.warn),
        CtxHealth::Bad => (tr("contextWindow.health.bad", cx), pal.bad_bg, pal.bad),
    };

    let free = win.saturating_sub(data.used_tokens);
    let sub_text = if win > 0 {
        let head = match data.headroom_requests {
            Some(n) if n >= 999 => tr("contextWindow.headroomPlenty", cx),
            Some(n) => tr_vars("contextWindow.headroomReq", &[("n", n.to_string())], cx),
            None => tr_vars("contextWindow.freeFmt", &[("tokens", fmt_k(free))], cx),
        };
        format!(
            "{} · {head}",
            tr_vars(
                "contextWindow.pctFull",
                &[("pct", format!("{fill_pct}%"))],
                cx
            )
        )
    } else {
        tr("contextWindow.windowUnknown", cx)
    };

    let (hit_str, hit_pct_w, cache_sub) = if data.has_cache_data {
        let fresh = data.cache_total.saturating_sub(data.cache_read);
        let pct_w = if data.cache_total > 0 {
            (data.cache_read as f32 / data.cache_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (
            hit_pct_str(data.cache_read, data.cache_total),
            pct_w,
            tr_vars(
                "contextWindow.cacheBreakdown",
                &[
                    ("cached", fmt_k(u64::from(data.cache_read))),
                    ("fresh", fmt_k(u64::from(fresh))),
                ],
                cx,
            ),
        )
    } else if data.count_state == CtxCountState::Live {
        ("—".to_string(), 0.0, tr("contextWindow.cachePending", cx))
    } else {
        ("—".to_string(), 0.0, tr("contextWindow.cacheNone", cx))
    };

    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w(px(170.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_3)
                                .child(tr("contextWindow.usedLabel", cx)),
                        )
                        .when(win > 0, |row| {
                            row.child(
                                div()
                                    .h(px(17.0))
                                    .px(px(7.0))
                                    .rounded(px(99.0))
                                    .bg(h_bg)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.0))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(h_fg)
                                    .child(h_label),
                            )
                        })
                        .child(context_ring("inspector-ctx-ring", fill_pct_f32, t)),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(24.0))
                                .line_height(px(28.0))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(t.fg)
                                .child(fmt_k(data.used_tokens)),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.fg_3)
                                .child(if win > 0 {
                                    format!("/ {} token", fmt_k(win))
                                } else {
                                    "token".to_string()
                                }),
                        ),
                )
                .child(
                    div()
                        .id("inspector-ctx-remaining")
                        .debug_selector(|| "inspector-ctx-remaining".into())
                        .text_size(px(11.0))
                        .text_color(t.fg_3)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(sub_text),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(150.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg_3)
                        .child(tr("contextWindow.cacheLabel", cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(px(24.0))
                                .line_height(px(28.0))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(if data.has_cache_data { t.fg } else { t.fg_4 })
                                .child(hit_str),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(t.fg_3)
                                .child(tr("contextWindow.cacheHitWord", cx)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .my(px(2.0))
                        .rounded(px(99.0))
                        .bg(t.fill)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded(px(99.0))
                                .w(gpui_kit::relative(hit_pct_w))
                                .bg(pal.ok),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.fg_3)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(cache_sub),
                ),
        )
}

/// 渲染压缩历史可展开摘要条。
pub(super) fn render_compaction_row(
    compactions: &CompactionStats,
    show_detail: bool,
    t: &ZhuyeTheme,
    hover_bg: gpui_kit::Hsla,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id("inspector-compaction-toggle")
        .pt(px(6.0))
        .border_t_1()
        .border_color(t.line)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_click(cx.listener(|this, _, _, cx| {
            this.show_compaction_detail = !this.show_compaction_detail;
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(t.fs_xs))
                .child(
                    div()
                        .text_color(t.fg_3)
                        .child(tr("inspector.compactions", cx)),
                )
                .child(div().text_color(t.fg_2).child(format!(
                    "{} (-{})",
                    compactions.count,
                    format_number(compactions.tokens_saved)
                ))),
        )
        .when(show_detail && compactions.last.is_some(), |el| {
            el.child(
                div()
                    .mt(px(4.0))
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(compactions.last.clone().unwrap_or_default()),
            )
        })
}
