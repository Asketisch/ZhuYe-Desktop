//! 检查器概览主卡片：「上下文窗口」视图（折叠头 / 用量与缓存 / Map & Grid / 内容 / 本会话）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use super::inspector::InspectorView;
use super::inspector_ctx_contents::{render_card_footer, render_contents_section};
use super::inspector_ctx_data::{CtxCountState, CtxWindowData, fmt_k, pct_round};
use super::inspector_ctx_die::SiliconDieView;
use super::inspector_ctx_kpis::{render_compaction_row, render_top_kpis};
use super::inspector_ctx_legend::{render_legend_and_look, render_session_sparkline};
use super::inspector_ctx_map::{InspectorCtxUiState, render_context_viz, render_folded_stack_bar};
use crate::stores::types::CompactionStats;
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{tr, with_tooltip};

/// 渲染检查器概览顶部的「上下文窗口」卡片。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_inspector_context_card(
    data: Option<&CtxWindowData>,
    compactions: &CompactionStats,
    show_compaction_detail: bool,
    ui: &InspectorCtxUiState,
    die_view: &Entity<SiliconDieView>,
    dock_width: u32,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> AnyElement {
    let Some(data) = data else {
        return empty_context_card(t, cx);
    };

    let measured_w = ui
        .viz_bounds
        .get()
        .map(|b| b.size.width.as_f32())
        .filter(|&w| w > 40.0)
        .unwrap_or_else(|| (dock_width as f32 - 56.0).clamp(260.0, 880.0));

    let fill_hover = t.fill;
    div()
        .id("inspector-ctx-card")
        .debug_selector(|| "inspector-ctx-card".into())
        .w_full()
        .rounded(px(RADIUS_LG))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_card_header(data, ui, t, pal, cx))
        .when(!ui.folded, |card| {
            card.child(render_top_kpis(data, t, pal, cx))
                .when(compactions.count > 0, |this| {
                    this.child(render_compaction_row(
                        compactions,
                        show_compaction_detail,
                        t,
                        fill_hover,
                        cx,
                    ))
                })
                .when(data.used_tokens > 0 || data.window_tokens > 0, |this| {
                    this.child(render_context_viz(
                        data, ui, die_view, measured_w, t, pal, cx,
                    ))
                    .child(render_legend_and_look(data, ui, t, pal, cx))
                })
                .child(render_contents_section(data, ui, t, pal, cx))
                .child(render_card_footer(data, t, cx))
                .when(!data.series.is_empty(), |this| {
                    this.child(render_session_sparkline(data, ui, t, pal, cx))
                })
        })
        .into_any_element()
}

fn empty_context_card(t: &ZhuyeTheme, cx: &App) -> AnyElement {
    div()
        .id("inspector-ctx-card")
        .debug_selector(|| "inspector-ctx-card".into())
        .w_full()
        .rounded(px(RADIUS_LG))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(t.fs_md))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(tr("contextWindow.title", cx)),
        )
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_4)
                .child(tr("inspector.contextEmpty", cx)),
        )
        .into_any_element()
}

fn render_card_header(
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    let fold_icon = if ui.folded {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let hover_bg = t.fill;
    let fill_pct = if data.window_tokens > 0 {
        pct_round(data.used_tokens as f64 / data.window_tokens as f64)
    } else {
        0
    };

    let (st_label, st_tip, st_dot, st_bg, st_fg) = match data.count_state {
        CtxCountState::Live => (
            tr("contextWindow.state.live", cx),
            tr("contextWindow.state.liveTip", cx),
            pal.ok,
            pal.ok_bg,
            pal.ok,
        ),
        CtxCountState::Counted => (
            tr("contextWindow.state.counted", cx),
            tr("contextWindow.state.countedTip", cx),
            pal.ok,
            t.fill,
            t.fg_2,
        ),
        CtxCountState::Estimated => (
            tr("contextWindow.state.estimated", cx),
            tr("contextWindow.state.estimatedTip", cx),
            t.fg_4,
            t.fill,
            t.fg_2,
        ),
    };

    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .id("ctx-fold-btn")
                .debug_selector(|| "ctx-fold-btn".into())
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(4.0))
                .py(px(2.0))
                .rounded(px(RADIUS_SM))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ctx_ui.folded = !this.ctx_ui.folded;
                    cx.notify();
                }))
                .child(Icon::new(fold_icon).size(px(12.0)).text_color(t.fg_4))
                .child(
                    div()
                        .text_size(px(t.fs_md))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .whitespace_nowrap()
                        .child(tr("contextWindow.title", cx)),
                ),
        )
        .when(ui.folded, |hdr| {
            let short = if data.window_tokens > 0 {
                format!(
                    "{} / {} · {fill_pct}%",
                    fmt_k(data.used_tokens),
                    fmt_k(data.window_tokens)
                )
            } else {
                fmt_k(data.used_tokens)
            };
            hdr.child(
                div()
                    .flex_1()
                    .min_w(px(60.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.fg_3)
                            .whitespace_nowrap()
                            .child(short),
                    )
                    .child(render_folded_stack_bar(data, pal, t)),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_w(px(0.0))
                .flex_shrink_1()
                .when(
                    !data.provider.is_empty() || !data.model.is_empty(),
                    |route| {
                        route
                            .when(!data.provider.is_empty(), |r| {
                                r.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_size(px(11.5))
                                        .text_color(t.fg_2)
                                        .whitespace_nowrap()
                                        .child(
                                            Icon::new(IconName::Bot)
                                                .size(px(12.0))
                                                .text_color(t.fg_3),
                                        )
                                        .child(data.provider.clone()),
                                )
                            })
                            .when(!data.provider.is_empty() && !data.model.is_empty(), |r| {
                                r.child(div().text_size(px(11.5)).text_color(t.fg_4).child("›"))
                            })
                            .when(!data.model.is_empty(), |r| {
                                r.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .min_w(px(0.0))
                                        .child(
                                            Icon::new(IconName::Cpu)
                                                .size(px(11.5))
                                                .text_color(pal.bad),
                                        )
                                        .child(
                                            div()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_size(px(11.0))
                                                .text_color(t.fg_3)
                                                .child(data.model.clone()),
                                        ),
                                )
                            })
                    },
                )
                .child(with_tooltip(
                    div()
                        .id("ctx-state-pill")
                        .h(px(20.0))
                        .px(px(8.0))
                        .rounded(px(99.0))
                        .bg(st_bg)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(st_dot))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(st_fg)
                                .whitespace_nowrap()
                                .child(st_label),
                        ),
                    st_tip,
                )),
        )
}
