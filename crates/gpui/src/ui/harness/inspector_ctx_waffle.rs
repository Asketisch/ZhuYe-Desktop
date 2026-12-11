//! 检查器「上下文窗口」400 格华夫矩阵渲染与悬浮提示框浮层。

use gpui_kit::{
    AnyElement, App, BorderStyle, Bounds, Context, Corners, Edges, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point,
    StatefulInteractiveElement as _, Styled, div, point, prelude::FluentBuilder as _, px, quad,
    size,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{CtxGridCell, CtxItem, CtxWindowData, fmt_k, pct_round};
use super::inspector_ctx_map::{
    CtxFilter, CtxHover, InspectorCtxUiState, localized_item_name, part_color,
};
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::{tr, tr_vars};

/// 渲染 400 格华夫矩阵（单层 GPU canvas 绘制 + 坐标命中检测）。
pub(super) fn render_waffle_grid(
    cells: &[Option<CtxGridCell>],
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    viz_width: f32,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> AnyElement {
    let cols: usize = if viz_width <= 480.0 { 25 } else { 50 };
    let rows = (cells.len() + cols - 1) / cols;
    let gap = 2.0f32;
    let cell_side =
        ((viz_width - gap * (cols.saturating_sub(1) as f32)) / cols as f32).clamp(4.0, 14.0);
    let grid_h = rows as f32 * cell_side + (rows.saturating_sub(1) as f32) * gap;

    let cells_paint = cells.to_vec();
    let cells_len = cells.len();
    let hover = ui.hover.clone();
    let parts_snapshot = data.parts.clone();
    let pal_c = pal.clone();
    let free_col = t.fill;
    let bounds_cell = ui.waffle_bounds.clone();
    let bounds_move = ui.waffle_bounds.clone();
    let bounds_click = ui.waffle_bounds.clone();
    let cells_click = cells.to_vec();

    div()
        .id("ctx-waffle-box")
        .debug_selector(|| "ctx-waffle-box".into())
        .w_full()
        .h(px(grid_h))
        .cursor_pointer()
        .child(
            gpui_kit::canvas(
                move |b, _, _| {
                    bounds_cell.set(Some(b));
                },
                move |b, (), window, _| {
                    let bw = b.size.width.as_f32();
                    let step = (bw + gap) / cols as f32;
                    let side = (step - gap).max(2.0);
                    let focus_kind = match &hover {
                        Some(CtxHover::Part(k)) => Some(Some(*k)),
                        Some(CtxHover::Free) => Some(None),
                        Some(CtxHover::Cell(i)) => {
                            Some(cells_paint.get(*i).and_then(|c| c.map(|x| x.kind)))
                        }
                        _ => None,
                    };
                    for (i, cell) in cells_paint.iter().enumerate() {
                        let col = i % cols;
                        let row = i / cols;
                        let cx_pos = b.origin.x + px(col as f32 * step);
                        let cy_pos = b.origin.y + px(row as f32 * (side + gap));
                        let mut color = cell.map_or(free_col, |c| part_color(c.kind, &pal_c));
                        let highlighted = match (&hover, cell) {
                            (Some(CtxHover::Row(k, name)), Some(c)) if c.kind == *k => {
                                parts_snapshot
                                    .iter()
                                    .find(|p| p.kind == *k)
                                    .and_then(|p| p.items.get(c.item_index))
                                    .is_some_and(|it| it.name == *name)
                            }
                            _ => false,
                        };
                        if let Some(CtxHover::Row(..)) = &hover {
                            if !highlighted {
                                color = color.opacity(0.18);
                            }
                        } else if let Some(target_kind) = focus_kind
                            && cell.map(|c| c.kind) != target_kind
                        {
                            color = color.opacity(0.18);
                        }
                        let rect = Bounds::new(point(cx_pos, cy_pos), size(px(side), px(side)));
                        window.paint_quad(quad(
                            rect,
                            Corners::all(px(2.0)),
                            color,
                            Edges::all(px(0.0)),
                            Hsla::transparent_black(),
                            BorderStyle::Solid,
                        ));
                    }
                },
            )
            .size_full(),
        )
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
            if let Some(idx) =
                hit_waffle_index(bounds_move.get(), ev.position, cols, rows, cells_len)
                && this.ctx_ui.hover != Some(CtxHover::Cell(idx))
            {
                this.ctx_ui.hover = Some(CtxHover::Cell(idx));
                cx.notify();
            }
        }))
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if !*hovered && matches!(this.ctx_ui.hover, Some(CtxHover::Cell(_))) {
                this.ctx_ui.hover = None;
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if let Some(idx) = hit_waffle_index(
                    bounds_click.get(),
                    ev.position,
                    cols,
                    rows,
                    cells_click.len(),
                ) && let Some(Some(cell)) = cells_click.get(idx)
                {
                    this.ctx_ui.filter = if this.ctx_ui.filter == CtxFilter::Part(cell.kind) {
                        CtxFilter::All
                    } else {
                        CtxFilter::Part(cell.kind)
                    };
                    this.ctx_ui.show_all = false;
                    this.sync_die_interaction(cx);
                    cx.notify();
                }
            }),
        )
        .into_any_element()
}

fn hit_waffle_index(
    bounds: Option<Bounds<Pixels>>,
    pos: Point<Pixels>,
    cols: usize,
    rows: usize,
    len: usize,
) -> Option<usize> {
    let b = bounds?;
    let rx = (pos.x - b.origin.x).as_f32();
    let ry = (pos.y - b.origin.y).as_f32();
    let bw = b.size.width.as_f32();
    let bh = b.size.height.as_f32();
    if rx < 0.0 || ry < 0.0 || bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let col = ((rx / bw) * cols as f32).floor() as usize;
    let row = ((ry / bh) * rows as f32).floor() as usize;
    if col >= cols || row >= rows {
        return None;
    }
    let idx = row * cols + col;
    (idx < len).then_some(idx)
}

/// 渲染华夫格单元悬浮提示浮层。
pub(super) fn render_cell_tooltip(
    cell: Option<&CtxGridCell>,
    data: &CtxWindowData,
    pal: &CtxPalette,
    cx: &App,
) -> AnyElement {
    let Some(c) = cell else {
        let free = data.window_tokens.saturating_sub(data.used_tokens);
        return tooltip_shell(
            pal,
            None,
            tr("contextWindow.freeSpace", cx),
            fmt_k(free),
            &[],
            None,
            cx,
        );
    };
    let part = data.parts.iter().find(|p| p.kind == c.kind);
    let ptok = part.map_or(0, |p| p.tokens);
    let pct_v = pct_round(f64::from(ptok) / (data.used_tokens.max(1) as f64));
    let items = part.map_or(&[][..], |p| p.items.as_slice());
    tooltip_shell(
        pal,
        Some(part_color(c.kind, pal)),
        tr(c.kind.label_i18n(), cx),
        format!("{} · {pct_v}%", fmt_k(u64::from(ptok))),
        items,
        Some(c.item_index),
        cx,
    )
}

fn tooltip_shell(
    pal: &CtxPalette,
    dot_color: Option<Hsla>,
    title: String,
    right: String,
    items: &[CtxItem],
    highlight_idx: Option<usize>,
    cx: &App,
) -> AnyElement {
    let fg = pal.tip_fg;
    let muted = pal.tip_muted;
    div()
        .p(px(9.0))
        .rounded(px(9.0))
        .bg(pal.tip_bg)
        .border_1()
        .border_color(pal.tip_border)
        .text_color(fg)
        .text_size(px(11.5))
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .when_some(dot_color, |row, col| {
                    row.child(div().w(px(8.0)).h(px(8.0)).rounded(px(2.5)).bg(col))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(title),
                )
                .child(div().text_color(muted).text_size(px(11.0)).child(right)),
        )
        .children(items.iter().take(4).enumerate().map(|(i, it)| {
            let on = highlight_idx == Some(i);
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_color(if on { fg } else { muted })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(localized_item_name(it, cx)),
                )
                .child(div().child(fmt_k(u64::from(it.tokens))))
        }))
        .when(items.len() > 4, |this| {
            this.child(div().text_size(px(10.5)).text_color(muted).child(tr_vars(
                "contextWindow.item.more",
                &[("n", (items.len() - 4).to_string())],
                cx,
            )))
        })
        .into_any_element()
}
