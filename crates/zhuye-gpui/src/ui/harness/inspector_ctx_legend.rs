//! 检查器「上下文窗口」图例行、视图切换胶囊与「本会话」火花折线图渲染。

use gpui_kit::{
    BorderStyle, Bounds, Context, Corners, Edges, Hsla, InteractiveElement as _, MouseMoveEvent,
    ParentElement as _, PathBuilder, Pixels, StatefulInteractiveElement as _, Styled, div, point,
    prelude::FluentBuilder as _, px, quad, size,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{CtxWindowData, fmt_k, pct_round};
use super::inspector_ctx_map::{CtxFilter, CtxHover, CtxLook, InspectorCtxUiState, part_color};
use crate::stores::types::TokenPoint;
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars, with_tooltip};

/// 渲染图例条（各类目色块 + 名称 + token 量 + 剩余空间）与右侧 Map/Grid 视图切换开关。
pub(crate) fn render_legend_and_look(
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    let free = data.window_tokens.saturating_sub(data.used_tokens);
    div()
        .w_full()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .children(data.parts.iter().filter(|p| p.tokens > 0).map(|part| {
                    let kind = part.kind;
                    let col = part_color(kind, pal);
                    with_tooltip(
                        div()
                            .id(("ctx-leg", kind as usize))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .py(px(1.0))
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .child(div().w(px(8.0)).h(px(8.0)).rounded(px(2.5)).bg(col))
                            .child(div().text_color(t.fg_2).child(tr(kind.label_i18n(), cx)))
                            .child(
                                div()
                                    .text_color(t.fg_4)
                                    .child(fmt_k(u64::from(part.tokens))),
                            )
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.ctx_ui.hover = Some(CtxHover::Part(kind));
                                } else if this.ctx_ui.hover == Some(CtxHover::Part(kind)) {
                                    this.ctx_ui.hover = None;
                                }
                                this.sync_die_interaction(cx);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ctx_ui.filter = if this.ctx_ui.filter == CtxFilter::Part(kind)
                                {
                                    CtxFilter::All
                                } else {
                                    CtxFilter::Part(kind)
                                };
                                this.ctx_ui.show_all = false;
                                this.sync_die_interaction(cx);
                                cx.notify();
                            })),
                        tr(kind.note_i18n(), cx),
                    )
                }))
                .when(free > 0 && data.window_tokens > 0, |row| {
                    row.child(
                        div()
                            .id("ctx-leg-free")
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .py(px(1.0))
                            .text_size(px(11.5))
                            .child(
                                div()
                                    .w(px(8.0))
                                    .h(px(8.0))
                                    .rounded(px(2.5))
                                    .bg(t.fill)
                                    .border_1()
                                    .border_color(t.line),
                            )
                            .child(
                                div()
                                    .text_color(t.fg_2)
                                    .child(tr("contextWindow.freeSpace", cx)),
                            )
                            .child(div().text_color(t.fg_4).child(fmt_k(free)))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.ctx_ui.hover = Some(CtxHover::Free);
                                } else if this.ctx_ui.hover == Some(CtxHover::Free) {
                                    this.ctx_ui.hover = None;
                                }
                                this.sync_die_interaction(cx);
                                cx.notify();
                            })),
                    )
                }),
        )
        .child(render_look_switcher(ui.look, t, cx))
}

fn render_look_switcher(
    look: CtxLook,
    t: &ZhuyeTheme,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_shrink_0()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(7.0))
        .bg(t.fill)
        .child(
            look_btn(
                "ctx-look-die",
                tr("contextWindow.lookDie", cx),
                look == CtxLook::Die,
                true,
                t,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ctx_ui.look = CtxLook::Die;
                cx.notify();
            })),
        )
        .child(
            look_btn(
                "ctx-look-grid",
                tr("contextWindow.lookGrid", cx),
                look == CtxLook::Grid,
                false,
                t,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ctx_ui.look = CtxLook::Grid;
                cx.notify();
            })),
        )
}

fn look_btn(
    id: &'static str,
    tip: String,
    active: bool,
    is_die: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let fg = if active { t.fg } else { t.fg_4 };
    let icon = if is_die {
        // 微缩三阶晶柱阵列图标（对应 3D 硅晶核心沙盘）
        div()
            .w(px(12.0))
            .h(px(10.5))
            .flex()
            .items_end()
            .justify_center()
            .gap(px(1.5))
            .child(div().w(px(2.6)).h(px(6.0)).rounded(px(1.0)).bg(fg))
            .child(div().w(px(2.6)).h(px(10.0)).rounded(px(1.0)).bg(fg))
            .child(div().w(px(2.6)).h(px(7.5)).rounded(px(1.0)).bg(fg))
    } else {
        div()
            .w(px(10.5))
            .h(px(10.5))
            .flex()
            .flex_col()
            .gap(px(1.5))
            .children((0..3).map(|_| {
                div()
                    .flex()
                    .gap(px(1.5))
                    .children((0..3).map(|_| div().w(px(2.5)).h(px(2.5)).rounded(px(0.8)).bg(fg)))
            }))
    };

    with_tooltip(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .w(px(24.0))
            .h(px(20.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(active, |b| {
                b.bg(t.surface_2).border_1().border_color(t.line)
            })
            .child(icon),
        tip,
    )
}

/// 渲染「本会话」火花折线图行（平滑面积填充 + 折线 + 窗口上限虚线 + 尾点空心标记）。
pub(crate) fn render_session_sparkline(
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    let series = data.series.clone();
    let window_tokens = data.window_tokens;
    let line_col = pal.chat;
    let area_col = pal.chat.opacity(0.15);
    let win_col = t.line_2;
    let card_bg = t.surface;
    let hover_idx = ui.spark_hover_idx;
    let count_n = series.len();
    let bounds_cell = ui.spark_bounds.clone();
    let bounds_move = ui.spark_bounds.clone();

    let count_label = if count_n == 1 {
        tr("contextWindow.requestOne", cx)
    } else {
        tr_vars(
            "contextWindow.requestMany",
            &[("n", count_n.to_string())],
            cx,
        )
    };

    let hover_note = hover_idx.and_then(|i| series.get(i)).map(|pt| {
        if window_tokens > 0 {
            let p = pct_round(f64::from(pt.input) / window_tokens as f64);
            tr_vars(
                "contextWindow.sparkTipWindow",
                &[
                    ("n", pt.seq.to_string()),
                    ("tokens", fmt_k(u64::from(pt.input))),
                    ("window", fmt_k(window_tokens)),
                    ("pct", format!("{p}%")),
                ],
                cx,
            )
        } else {
            tr_vars(
                "contextWindow.sparkTip",
                &[
                    ("n", pt.seq.to_string()),
                    ("tokens", fmt_k(u64::from(pt.input))),
                ],
                cx,
            )
        }
    });

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg_3)
                        .child(tr("contextWindow.thisSession", cx)),
                )
                .child(
                    div()
                        .id("ctx-spark-box")
                        .flex_1()
                        .min_w(px(60.0))
                        .h(px(34.0))
                        .child(
                            gpui_kit::canvas(
                                move |b, _, _| {
                                    bounds_cell.set(Some(b));
                                },
                                move |b, (), window, _| {
                                    paint_sparkline(
                                        b,
                                        &series,
                                        window_tokens,
                                        hover_idx,
                                        line_col,
                                        area_col,
                                        win_col,
                                        card_bg,
                                        window,
                                    );
                                },
                            )
                            .size_full(),
                        )
                        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                            if let Some(b) = bounds_move.get()
                                && count_n > 0
                            {
                                let bw = b.size.width.as_f32().max(1.0);
                                let rx = (ev.position.x - b.origin.x).as_f32().clamp(0.0, bw);
                                let idx = ((rx / bw) * count_n as f32).floor() as usize;
                                let clamped = idx.min(count_n - 1);
                                if this.ctx_ui.spark_hover_idx != Some(clamped) {
                                    this.ctx_ui.spark_hover_idx = Some(clamped);
                                    cx.notify();
                                }
                            }
                        }))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if !*hovered && this.ctx_ui.spark_hover_idx.is_some() {
                                this.ctx_ui.spark_hover_idx = None;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(t.fg_3)
                        .child(count_label),
                ),
        )
        .when_some(hover_note, |this, tip_str| {
            this.child(div().text_size(px(10.5)).text_color(t.fg_3).child(tip_str))
        })
}

#[allow(clippy::too_many_arguments)]
fn paint_sparkline(
    bounds: Bounds<Pixels>,
    series: &[TokenPoint],
    window_tokens: u64,
    hover_idx: Option<usize>,
    line_col: Hsla,
    area_col: Hsla,
    win_col: Hsla,
    card_bg: Hsla,
    window: &mut gpui_kit::Window,
) {
    if series.is_empty() {
        return;
    }
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let pad = 3.0f32;
    let peak = series.iter().map(|p| p.input as f32).fold(1.0f32, f32::max);
    let win_f = window_tokens as f32;
    let top = if win_f > 0.0 && peak > win_f * 0.6 {
        win_f.max(peak)
    } else {
        peak * 1.2
    }
    .max(1.0);

    let x_at = |i: usize| -> f32 {
        if series.len() < 2 {
            ox + w * 0.5
        } else {
            ox + pad + (i as f32 / (series.len() - 1) as f32) * (w - pad * 2.0)
        }
    };
    let y_at = |tok: f32| -> f32 { oy + h - pad - (tok / top) * (h - pad * 2.0) };

    if win_f > 0.0 && win_f <= top {
        let wy = y_at(win_f);
        let mut dash = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
        dash.move_to(point(px(ox), px(wy)));
        dash.line_to(point(px(ox + w), px(wy)));
        if let Ok(path) = dash.build() {
            window.paint_path(path, win_col);
        }
    }

    if series.len() > 1 {
        let mut area = PathBuilder::fill();
        let mut stroke = PathBuilder::stroke(px(1.6));
        for (i, pt) in series.iter().enumerate() {
            let p = point(px(x_at(i)), px(y_at(pt.input as f32)));
            if i == 0 {
                area.move_to(p);
                stroke.move_to(p);
            } else {
                area.line_to(p);
                stroke.line_to(p);
            }
        }
        area.line_to(point(px(x_at(series.len() - 1)), px(oy + h)));
        area.line_to(point(px(x_at(0)), px(oy + h)));
        area.close();
        if let Ok(path) = area.build() {
            window.paint_path(path, area_col);
        }
        if let Ok(path) = stroke.build() {
            window.paint_path(path, line_col);
        }
    }

    let dot_idx = hover_idx.unwrap_or(series.len() - 1).min(series.len() - 1);
    let dx = x_at(dot_idx);
    let dy = y_at(series[dot_idx].input as f32);
    let dot_rect = Bounds::new(point(px(dx - 3.5), px(dy - 3.5)), size(px(7.0), px(7.0)));
    window.paint_quad(quad(
        dot_rect,
        Corners::all(px(99.0)),
        card_bg,
        Edges::all(px(1.6)),
        line_col,
        BorderStyle::Solid,
    ));
}
