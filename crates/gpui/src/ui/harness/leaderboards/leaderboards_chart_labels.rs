//! Pareto 最优前沿节点的厂商圆角图标绘制与无重叠模型名称标签避让排布。

use gpui_kit::{
    App, BorderStyle, Bounds, Corners, Edges, Font, SharedString, TextAlign, TextRun,
    TransformationMatrix, Window, point, px, quad, size,
};
use zhuye_desktop_host::services::leaderboards::CostCapabilityPoint;

use crate::theme::ProviderBadgePalette;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::inspector::inspector_ctx_die_math::{ProjectedVertex, paint_canvas_label};
use crate::ui::settings::provider_icons::{ProviderBadgeSpec, resolve_provider_badge_spec};

/// 屏幕坐标轴对齐矩形盒（用于前沿图标与标签碰撞检测）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RectBox {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl RectBox {
    #[inline]
    pub fn from_center(cx: f32, cy: f32, half_w: f32, half_h: f32) -> Self {
        Self {
            x0: cx - half_w,
            y0: cy - half_h,
            x1: cx + half_w,
            y1: cy + half_h,
        }
    }

    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        self.x0 < other.x1 && self.x1 > other.x0 && self.y0 < other.y1 && self.y1 > other.y0
    }

    #[inline]
    pub fn fits_in(&self, area: &Self) -> bool {
        self.x0 >= area.x0 && self.x1 <= area.x1 && self.y0 >= area.y0 && self.y1 <= area.y1
    }
}

/// 单个前沿节点待绘制信息（屏幕坐标与活跃态）。
pub(super) struct FrontierNode<'a> {
    pub point: &'a CostCapabilityPoint,
    pub sx: f32,
    pub sy: f32,
    pub is_active: bool,
}

/// 经过避让计算后的标签落位结果。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LabelPlacement {
    pub text: String,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub align: TextAlign,
    pub bounds: RectBox,
}

/// 在给定可用区与图标占位的前提下，为各前沿节点计算互不重叠且不越界的标签落点。
pub(super) fn plan_frontier_label_placements(
    items: &[(&str, f32, f32, f32)],
    icon_half: f32,
    safe_area: RectBox,
    measure_short: &dyn Fn(&str) -> (String, f32),
) -> Vec<Option<LabelPlacement>> {
    const LABEL_H: f32 = 13.0;
    const PAD_Y: f32 = 2.0;
    const ICON_PAD: f32 = 3.0;

    let mut occupied: Vec<RectBox> = items
        .iter()
        .map(|&(_, sx, sy, _)| {
            RectBox::from_center(sx, sy, icon_half + ICON_PAD, icon_half + ICON_PAD)
        })
        .collect();

    let mut out = Vec::with_capacity(items.len());
    for &(name, sx, sy, full_w) in items {
        let mut chosen = try_candidates(
            name, sx, sy, full_w, LABEL_H, PAD_Y, icon_half, &safe_area, &occupied,
        );
        if chosen.is_none() {
            let (short_name, short_w) = measure_short(name);
            if !short_name.is_empty() && short_name != name {
                chosen = try_candidates(
                    &short_name,
                    sx,
                    sy,
                    short_w,
                    LABEL_H,
                    PAD_Y,
                    icon_half,
                    &safe_area,
                    &occupied,
                );
            }
        }
        if let Some(ref placed) = chosen {
            occupied.push(placed.bounds);
        }
        out.push(chosen);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn try_candidates(
    text: &str,
    sx: f32,
    sy: f32,
    text_w: f32,
    label_h: f32,
    pad_y: f32,
    icon_half: f32,
    safe_area: &RectBox,
    occupied: &[RectBox],
) -> Option<LabelPlacement> {
    let half_h = label_h * 0.5 + pad_y;
    let gap_x = icon_half + 5.0;
    let clear_y = icon_half + 3.0 + half_h + 0.5;
    let candidates: [(f32, f32, TextAlign); 10] = [
        (sx + gap_x, sy, TextAlign::Left),
        (sx - gap_x, sy, TextAlign::Right),
        (sx - icon_half - 4.0, sy - clear_y, TextAlign::Right),
        (sx + gap_x, sy + 14.0, TextAlign::Left),
        (sx + gap_x, sy - 14.0, TextAlign::Left),
        (sx - icon_half - 4.0, sy + clear_y, TextAlign::Right),
        (sx + icon_half + 2.0, sy + clear_y, TextAlign::Right),
        (sx + icon_half + 2.0, sy - clear_y, TextAlign::Right),
        (sx, sy - clear_y, TextAlign::Center),
        (sx, sy + clear_y, TextAlign::Center),
    ];

    for (ax, ay, align) in candidates {
        let (x0, x1) = match align {
            TextAlign::Left => (ax - 1.0, ax + text_w + 3.0),
            TextAlign::Right => (ax - text_w - 3.0, ax + 1.0),
            TextAlign::Center => (ax - text_w * 0.5 - 2.0, ax + text_w * 0.5 + 2.0),
        };
        let rect = RectBox {
            x0,
            y0: ay - half_h,
            x1,
            y1: ay + half_h,
        };
        if rect.fits_in(safe_area) && !occupied.iter().any(|occ| rect.intersects(occ)) {
            return Some(LabelPlacement {
                text: text.to_string(),
                anchor_x: ax,
                anchor_y: ay,
                align,
                bounds: rect,
            });
        }
    }
    None
}

fn measure_label_width(text: &str, font: &Font, font_size: f32, window: &Window) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let run = TextRun {
        len: text.len(),
        font: font.clone().bold(),
        color: gpui_kit::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(
            SharedString::from(text.to_string()),
            px(font_size),
            &[run],
            None,
        )
        .width
        .as_f32()
}

fn truncate_model_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

/// 在画布上批量绘制所有 Pareto 前沿节点的厂商圆角图标与无重叠模型名称。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_frontier_nodes_and_labels(
    nodes: &[FrontierNode<'_>],
    plot_bounds: RectBox,
    narrow: bool,
    t: &ZhuyeTheme,
    font: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    if nodes.is_empty() {
        return;
    }
    let badge_size = if narrow { 16.0 } else { 18.0 };
    let icon_half = badge_size * 0.5;
    let font_size = if narrow { 10.0 } else { 10.5 };

    let measured: Vec<(&str, f32, f32, f32)> = nodes
        .iter()
        .map(|n| {
            let w = measure_label_width(&n.point.display_name, font, font_size, window);
            (n.point.display_name.as_str(), n.sx, n.sy, w)
        })
        .collect();
    let safe_area = RectBox {
        x0: plot_bounds.x0 - 2.0,
        y0: plot_bounds.y0 - 8.0,
        x1: plot_bounds.x1 + 4.0,
        y1: plot_bounds.y1 + 2.0,
    };
    let placements = plan_frontier_label_placements(&measured, icon_half, safe_area, &|raw| {
        let short = truncate_model_label(raw, 10);
        let w = measure_label_width(&short, font, font_size, window);
        (short, w)
    });

    let pal = ProviderBadgePalette::from_theme(t);

    // 先画全部非激活节点徽章，再画标签文字；激活节点留在外层高亮绘制，确保遮挡层次清晰。
    for node in nodes.iter().filter(|n| !n.is_active) {
        paint_single_frontier_badge(
            node.point, node.sx, node.sy, badge_size, false, &pal, t, font, window, cx,
        );
    }
    for (node, placement) in nodes.iter().zip(placements.iter()) {
        if node.is_active {
            continue;
        }
        if let Some(placed) = placement {
            let bg_rect = Bounds::new(
                point(px(placed.bounds.x0), px(placed.bounds.y0 + 0.5)),
                size(
                    px(placed.bounds.x1 - placed.bounds.x0),
                    px((placed.bounds.y1 - placed.bounds.y0 - 1.0).max(11.0)),
                ),
            );
            window.paint_quad(quad(
                bg_rect,
                Corners::all(px(3.0)),
                t.bg.opacity(0.72),
                Edges::all(px(0.0)),
                t.bg.opacity(0.0),
                BorderStyle::Solid,
            ));
            paint_canvas_label(
                &placed.text,
                ProjectedVertex {
                    x: placed.anchor_x,
                    y: placed.anchor_y,
                    depth: 0.0,
                },
                0.0,
                font_size,
                true,
                t.fg,
                placed.align,
                font,
                window,
                cx,
            );
        }
    }
    if let Some(active) = nodes.iter().find(|n| n.is_active) {
        paint_single_frontier_badge(
            active.point,
            active.sx,
            active.sy,
            badge_size + 2.0,
            true,
            &pal,
            t,
            font,
            window,
            cx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_single_frontier_badge(
    pt: &CostCapabilityPoint,
    sx: f32,
    sy: f32,
    badge_size: f32,
    is_active: bool,
    pal: &ProviderBadgePalette,
    t: &ZhuyeTheme,
    font: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    let half = badge_size * 0.5;
    let radius = (badge_size * 0.25).min(4.5);

    if is_active {
        let halo = badge_size + 6.0;
        let halo_half = halo * 0.5;
        window.paint_quad(quad(
            Bounds::new(
                point(px(sx - halo_half), px(sy - halo_half)),
                size(px(halo), px(halo)),
            ),
            Corners::all(px(radius + 2.0)),
            t.accent_soft,
            Edges::all(px(1.0)),
            t.accent_line,
            BorderStyle::Solid,
        ));
    }

    let badge_rect = Bounds::new(
        point(px(sx - half), px(sy - half)),
        size(px(badge_size), px(badge_size)),
    );
    let inner_pad = (badge_size * 0.16).round().max(2.0);
    let inner_size = (badge_size - inner_pad * 2.0).max(8.0);
    let inner_rect = Bounds::new(
        point(px(sx - half + inner_pad), px(sy - half + inner_pad)),
        size(px(inner_size), px(inner_size)),
    );
    let border_col = if is_active {
        t.accent
    } else {
        pal.light_card_border
    };
    let border_w = if is_active { 1.5 } else { 1.0 };

    match resolve_provider_badge_spec(&pt.provider, &pt.display_name) {
        ProviderBadgeSpec::ColorImage {
            image,
            needs_light_card,
            ..
        } => {
            window.paint_quad(quad(
                badge_rect,
                Corners::all(px(radius)),
                if needs_light_card {
                    pal.light_card_bg
                } else {
                    t.surface_2
                },
                Edges::all(px(border_w)),
                border_col,
                BorderStyle::Solid,
            ));
            let _ = window.paint_image(
                inner_rect,
                inner_rect,
                Corners::all(px(2.0)),
                image,
                0,
                false,
            );
        }
        ProviderBadgeSpec::MonoSvg { key, svg_bytes } => {
            window.paint_quad(quad(
                badge_rect,
                Corners::all(px(radius)),
                pal.light_card_bg,
                Edges::all(px(border_w)),
                border_col,
                BorderStyle::Solid,
            ));
            let _ = window.paint_svg(
                inner_rect,
                SharedString::from(format!("__lb_chart_prov_{key}")),
                Some(svg_bytes),
                TransformationMatrix::unit(),
                pal.light_card_ink,
                cx,
            );
        }
        ProviderBadgeSpec::Monogram { letter, tone } => {
            window.paint_quad(quad(
                badge_rect,
                Corners::all(px(radius)),
                pal.tone_fill(tone),
                Edges::all(px(if is_active { 1.5 } else { 0.8 })),
                if is_active {
                    t.accent
                } else {
                    pal.light_card_border.opacity(0.45)
                },
                BorderStyle::Solid,
            ));
            let mut buf = [0u8; 4];
            let ch_str = letter.encode_utf8(&mut buf);
            paint_canvas_label(
                ch_str,
                ProjectedVertex {
                    x: sx,
                    y: sy + 0.5,
                    depth: 0.0,
                },
                0.0,
                (badge_size * 0.56).max(9.5),
                true,
                pal.monogram_fg,
                TextAlign::Center,
                font,
                window,
                cx,
            );
        }
    }
}
