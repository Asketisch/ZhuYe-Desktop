//! 「能力 / 调用成本」折线图 Canvas 光栅绘制与坐标拾取（无视图状态，纯绘制管线）。

use gpui_kit::{
    App, BorderStyle, Bounds, Corners, Edges, Font, Hsla, PathBuilder, Pixels, Point, TextAlign,
    Window, point, px, quad, size,
};
use zhuye_desktop_host::services::leaderboards::{ChartAxisBounds, CostCapabilityPoint};

use super::leaderboards_chart_labels::{FrontierNode, RectBox, paint_frontier_nodes_and_labels};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::inspector::inspector_ctx_die_math::{ProjectedVertex, paint_canvas_label};

/// 绘图区屏幕投影点缓存项（用于指针悬停与点击拾取）。
#[derive(Debug, Clone)]
pub(super) struct ProjectedCostDot {
    pub canonical_id: String,
    pub x: f32,
    pub y: f32,
}

/// 在指定像素半径内寻找距指针最近的散点 ID。
pub(super) fn find_nearest_dot(
    dots: &[ProjectedCostDot],
    pos: Point<Pixels>,
    max_radius: f32,
) -> Option<String> {
    let px_x = pos.x.as_f32();
    let px_y = pos.y.as_f32();
    let max_d2 = max_radius * max_radius;
    let mut best: Option<(f32, &str)> = None;
    for dot in dots {
        let dx = dot.x - px_x;
        let dy = dot.y - px_y;
        let d2 = dx * dx + dy * dy;
        if d2 <= max_d2 && best.is_none_or(|(bd, _)| d2 < bd) {
            best = Some((d2, dot.canonical_id.as_str()));
        }
    }
    best.map(|(_, id)| id.to_string())
}

/// 在 Canvas `paint` 阶段绘制网格、对数坐标刻度、散点、Pareto 最优前沿折线、厂商图标与悬浮提示卡。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_cost_chart(
    bounds: Bounds<Pixels>,
    points: &[CostCapabilityPoint],
    bounds_data: ChartAxisBounds,
    active_id: Option<&str>,
    t: &ZhuyeTheme,
    dots_out: &mut Vec<ProjectedCostDot>,
    window: &mut Window,
    cx: &mut App,
) {
    dots_out.clear();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    if w <= 60.0 || h <= 40.0 || points.is_empty() {
        return;
    }

    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let left = 38.0_f32;
    let right = 18.0_f32;
    let top = 20.0_f32;
    let bottom = 28.0_f32;
    let pw = (w - left - right).max(20.0);
    let ph = (h - top - bottom).max(20.0);

    let log_den = (1.0 + bounds_data.max_cost).ln().max(1e-6);
    let score_span = (bounds_data.max_score - bounds_data.min_score).max(1.0);
    let x_at = |cost: f64| -> f32 {
        let ratio = ((1.0 + cost.max(0.0)).ln() / log_den).clamp(0.0, 1.0) as f32;
        ox + left + ratio * pw
    };
    let y_at = |score: f64| -> f32 {
        let ratio = ((bounds_data.max_score - score) / score_span).clamp(0.0, 1.0) as f32;
        oy + top + ratio * ph
    };

    let ui_font: Font = window.text_style().font();
    let tick_col = t.fg_4;
    let grid_col = t.line;

    // 1. 水平虚线网格与纵轴刻度
    for i in 0..=4 {
        let frac = i as f32 / 4.0;
        let gy = oy + top + frac * ph;
        let mut dash = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
        dash.move_to(point(px(ox + left), px(gy)));
        dash.line_to(point(px(ox + left + pw), px(gy)));
        if let Ok(path) = dash.build() {
            window.paint_path(path, grid_col);
        }
        let val = bounds_data.max_score - (i as f64 / 4.0) * score_span;
        paint_canvas_label(
            &format!("{val:.0}"),
            ProjectedVertex {
                x: ox + left - 6.0,
                y: gy,
                depth: 0.0,
            },
            0.0,
            10.0,
            false,
            tick_col,
            TextAlign::Right,
            &ui_font,
            window,
            cx,
        );
    }

    // 2. 对数横轴成本刻度（expm1 反推 0 / 25% / 50% / 75% / 100%）
    for (idx, frac) in [0.0_f64, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
        let gx = ox + left + (frac as f32) * pw;
        let cost_val = (log_den * frac).exp_m1();
        let label = format!("${}", fmt_cost(cost_val));
        let align = match idx {
            0 => TextAlign::Left,
            4 => TextAlign::Right,
            _ => TextAlign::Center,
        };
        paint_canvas_label(
            &label,
            ProjectedVertex {
                x: gx,
                y: oy + top + ph + 14.0,
                depth: 0.0,
            },
            0.0,
            10.0,
            false,
            tick_col,
            align,
            &ui_font,
            window,
            cx,
        );
    }

    // 3. Pareto 最优前沿折线与淡色面积底衬
    let frontier_coords: Vec<(f32, f32)> = points
        .iter()
        .filter(|p| p.is_frontier)
        .map(|p| (x_at(p.cost_usd_1m), y_at(p.composite_score)))
        .collect();
    if frontier_coords.len() > 1 {
        let mut area = PathBuilder::fill();
        let mut line = PathBuilder::stroke(px(2.0));
        for (i, &(fx, fy)) in frontier_coords.iter().enumerate() {
            let pt = point(px(fx), px(fy));
            if i == 0 {
                area.move_to(pt);
                line.move_to(pt);
            } else {
                area.line_to(pt);
                line.line_to(pt);
            }
        }
        let base_y = oy + top + ph;
        area.line_to(point(px(frontier_coords.last().unwrap().0), px(base_y)));
        area.line_to(point(px(frontier_coords[0].0), px(base_y)));
        area.close();
        if let Ok(path) = area.build() {
            window.paint_path(path, t.accent.opacity(0.08));
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, t.accent);
        }
    }

    // 4. 散点记录与非前沿散点绘制（圆角精确等于半径，避免 SDF 裁空）
    let mut active_pt: Option<(&CostCapabilityPoint, f32, f32)> = None;
    let mut frontier_nodes = Vec::new();
    let has_active = active_id.is_some();

    for pt in points {
        let sx = x_at(pt.cost_usd_1m);
        let sy = y_at(pt.composite_score);
        dots_out.push(ProjectedCostDot {
            canonical_id: pt.canonical_id.clone(),
            x: sx,
            y: sy,
        });
        let is_active = active_id == Some(pt.canonical_id.as_str());
        if is_active {
            active_pt = Some((pt, sx, sy));
        }
        if pt.is_frontier {
            frontier_nodes.push(FrontierNode {
                point: pt,
                sx,
                sy,
                is_active,
            });
        } else if !is_active {
            let col = if has_active {
                t.fg_3.opacity(0.28)
            } else {
                t.fg_3.opacity(0.68)
            };
            paint_dot(sx, sy, 3.2, col, t.bg, 0.8, window);
        }
    }

    // 5. 若悬停/选中点为前沿或普通散点，先绘制十字准线（位于徽章与浮卡下方）
    if let Some((pt, sx, sy)) = active_pt {
        let mut cross = PathBuilder::stroke(px(1.0)).dash_array(&[px(2.0), px(3.0)]);
        cross.move_to(point(px(sx), px(oy + top)));
        cross.line_to(point(px(sx), px(oy + top + ph)));
        cross.move_to(point(px(ox + left), px(sy)));
        cross.line_to(point(px(ox + left + pw), px(sy)));
        if let Ok(path) = cross.build() {
            window.paint_path(path, t.accent.opacity(0.38));
        }
        if !pt.is_frontier {
            paint_dot(sx, sy, 8.0, t.accent_soft, t.accent_soft, 0.0, window);
            paint_dot(sx, sy, 4.8, t.accent, t.white, 1.6, window);
        }
    }

    // 6. 绘制 Pareto 前沿厂商圆角图标与碰撞避让后的模型名称标签
    let plot_rect = RectBox {
        x0: ox + left,
        y0: oy + top,
        x1: ox + left + pw,
        y1: oy + top + ph,
    };
    paint_frontier_nodes_and_labels(
        &frontier_nodes,
        plot_rect,
        pw < 460.0,
        t,
        &ui_font,
        window,
        cx,
    );

    // 7. 最顶层绘制悬停/选中详情浮卡
    if let Some((pt, sx, sy)) = active_pt {
        paint_active_tooltip(pt, sx, sy, bounds, t, &ui_font, window, cx);
    }
}

fn paint_dot(
    cx: f32,
    cy: f32,
    radius: f32,
    fill_col: Hsla,
    border_col: Hsla,
    border_w: f32,
    window: &mut Window,
) {
    let rect = Bounds::new(
        point(px(cx - radius), px(cy - radius)),
        size(px(radius * 2.0), px(radius * 2.0)),
    );
    // `Window::paint_quad` 不会自动钳制 `corner_radii`，必须精确传入半宽高 `radius`，
    // 否则 Metal `quad_sdf` 会把整个圆点裁成空白。
    window.paint_quad(quad(
        rect,
        Corners::all(px(radius)),
        fill_col,
        Edges::all(px(border_w)),
        border_col,
        BorderStyle::Solid,
    ));
}

#[allow(clippy::too_many_arguments)]
fn paint_active_tooltip(
    pt: &CostCapabilityPoint,
    sx: f32,
    sy: f32,
    bounds: Bounds<Pixels>,
    t: &ZhuyeTheme,
    font: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    let box_w = 172.0_f32;
    let box_h = 36.0_f32;
    let min_x = bounds.origin.x.as_f32() + 8.0;
    let max_x = (bounds.origin.x.as_f32() + bounds.size.width.as_f32() - box_w - 8.0).max(min_x);
    let min_y = bounds.origin.y.as_f32() + 6.0;
    let max_y = (bounds.origin.y.as_f32() + bounds.size.height.as_f32() - box_h - 6.0).max(min_y);

    let tx = if sx + 14.0 + box_w <= max_x + box_w {
        (sx + 12.0).clamp(min_x, max_x)
    } else {
        (sx - box_w - 12.0).clamp(min_x, max_x)
    };
    let ty = (sy - box_h - 10.0).clamp(min_y, max_y);

    let rect = Bounds::new(point(px(tx), px(ty)), size(px(box_w), px(box_h)));
    window.paint_quad(quad(
        rect,
        Corners::all(px(6.0)),
        t.surface_2,
        Edges::all(px(1.0)),
        t.accent_line,
        BorderStyle::Solid,
    ));

    let line1 = truncate_chars(&pt.display_name, 22);
    let line2 = format!(
        "#{} · {:.1} · ${}/1M",
        pt.composite_rank,
        pt.composite_score,
        fmt_cost(pt.cost_usd_1m)
    );
    paint_canvas_label(
        &line1,
        ProjectedVertex {
            x: tx + 8.0,
            y: ty + 11.0,
            depth: 0.0,
        },
        0.0,
        11.0,
        true,
        t.fg,
        TextAlign::Left,
        font,
        window,
        cx,
    );
    paint_canvas_label(
        &line2,
        ProjectedVertex {
            x: tx + 8.0,
            y: ty + 25.0,
            depth: 0.0,
        },
        0.0,
        10.0,
        false,
        t.fg_3,
        TextAlign::Left,
        font,
        window,
        cx,
    );
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

/// 统一格式化美元成本（小额保留两位或三位小数）。
pub(super) fn fmt_cost(cost: f64) -> String {
    if cost < 0.05 && cost > 0.0 {
        format!("{cost:.3}")
    } else if cost < 10.0 {
        format!("{cost:.2}")
    } else {
        format!("{cost:.1}")
    }
}
