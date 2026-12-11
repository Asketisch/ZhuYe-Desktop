//! 3D 硅晶核心体块沙盘渲染管线（基板、合批纳米单元、容积总线刻度与晶柱排序绘制）。

use gpui_kit::{
    App, Bounds, Font, Hsla, PathBuilder, Pixels, TextAlign, Window, linear_color_stop,
    linear_gradient, px,
};

use super::inspector_ctx_data::fmt_k;
use super::inspector_ctx_die_data::{DieSceneModel, MAX_DIE_MONOLITHS};
use super::inspector_ctx_die_math::{
    Camera3D, PrismPaintStyle, PrismSpec, ProjectedVertex, append_quad_subpath, paint_canvas_label,
    paint_prism_3d, paint_quad_poly, paint_segment,
};
use super::inspector_ctx_map::{CtxFilter, CtxHover, part_color};
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::tr_vars;

/// 硅晶基板世界半宽。
const DIE_HALF: f32 = 172.0;
const SLAB_THICK: f32 = 16.0;

/// 鼠标三维拾取缓存条目（由 `paint_die_scene` 原地填充、跨帧复用以零化分配）。
#[derive(Debug, Clone)]
pub struct DieHitRegion {
    pub index: usize,
    pub polys: [[ProjectedVertex; 4]; 3],
    pub depth: f32,
}

/// 单帧三维场景绘制参数快照。
pub struct DiePaintFrame<'a> {
    pub scene: &'a DieSceneModel,
    pub yaw: f32,
    pub pitch: f32,
    pub explode: f32,
    pub lifts: &'a [f32],
    pub local_hover: Option<usize>,
    pub external_hover: Option<&'a CtxHover>,
    pub filter: CtxFilter,
    pub theme: &'a ZhuyeTheme,
    pub pal: &'a CtxPalette,
}

/// 在单次 `canvas` paint 阶段完成全 3D 硅晶沙盘光栅提交，并原地回写 `hit_out` 供精确拾取。
pub fn paint_die_scene(
    bounds: Bounds<Pixels>,
    frame: &DiePaintFrame<'_>,
    hit_out: &mut Vec<DieHitRegion>,
    window: &mut Window,
    cx: &mut App,
) {
    hit_out.clear();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    if w <= 24.0 || h <= 24.0 {
        return;
    }

    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let pal = frame.pal;
    let scene = frame.scene;

    // 0. 视口硬件舞台纵深渐变底板
    window.paint_quad(gpui_kit::fill(
        bounds,
        linear_gradient(
            180.0,
            linear_color_stop(pal.die_stage_bg, 0.0),
            linear_color_stop(pal.die_stage_bg_edge, 1.0),
        ),
    ));

    let scale = (w / 530.0).min(h / 385.0).max(0.28);
    let cam = Camera3D {
        yaw: frame.yaw,
        pitch: frame.pitch,
        cx: ox + w * 0.50,
        cy: oy + h * 0.56,
        scale,
    };
    let ui_font: Font = window.text_style().font();

    let substrate_style = |base_color: Hsla, alpha: f32| PrismPaintStyle {
        base_color,
        specular_color: pal.die_specular,
        cache_color: pal.die_cache,
        alpha,
        highlighted: false,
        dimmed: false,
        scanlines: 0,
        cached_glow: false,
    };

    // 1. 1M / 窗口容量 黑曜石硅晶圆基板
    paint_prism_3d(
        &cam,
        &PrismSpec {
            x0: -DIE_HALF,
            x1: DIE_HALF,
            y0: -SLAB_THICK,
            y1: 0.0,
            z0: -DIE_HALF,
            z1: DIE_HALF,
        },
        -SLAB_THICK,
        substrate_style(pal.die_slab_base, 0.95),
        false,
        window,
    );

    // 2. 外围 8×8 蚀刻纳米存储单元矩阵（闲置与点亮分两组各仅 2 个合批 Draw Call）
    paint_nano_cell_matrix(&cam, scene, pal, window);

    // 3. 基板前沿线性容量总线刻度条 + 85% 压缩警戒刻度点
    paint_substrate_bus_gauge(&cam, scene, pal, window);

    // 4. 中央抬升活跃计算核心台面
    let core_half = 96.0 + frame.explode * 22.0;
    paint_prism_3d(
        &cam,
        &PrismSpec {
            x0: -core_half,
            x1: core_half,
            y0: 0.0,
            y1: 6.0,
            z0: -core_half,
            z1: core_half,
        },
        0.0,
        substrate_style(pal.die_island_base, 0.74),
        false,
        window,
    );

    // 5. 在核心台面上按严格 Z 深度从远到近绘制多座光学晶柱体块
    paint_monoliths(&cam, frame, &ui_font, hit_out, window, cx);

    // 6. 基板前方技术规格铭文
    if w >= 240.0 {
        let free = scene.window_tokens.saturating_sub(scene.used_tokens);
        let win_str = if scene.window_tokens > 0 {
            fmt_k(scene.window_tokens)
        } else {
            "—".to_string()
        };
        let caption = tr_vars(
            "contextWindow.die.substrate",
            &[
                ("win", win_str),
                ("used", fmt_k(scene.used_tokens)),
                ("free", fmt_k(free)),
            ],
            cx,
        );
        let sub_pt = cam.project(0.0, -11.0, DIE_HALF + 20.0);
        let cap_col = if frame.theme.is_dark {
            frame.theme.fg_3.opacity(0.86)
        } else {
            frame.theme.fg_2.opacity(0.82)
        };
        paint_canvas_label(
            &caption,
            sub_pt,
            2.0,
            9.5,
            false,
            cap_col,
            TextAlign::Center,
            &ui_font,
            window,
            cx,
        );
    }
}

fn paint_nano_cell_matrix(
    cam: &Camera3D,
    scene: &DieSceneModel,
    pal: &CtxPalette,
    window: &mut Window,
) {
    const CELLS: usize = 8;
    let step = (DIE_HALF * 2.0 - 24.0) / CELLS as f32;
    let used_ratio = if scene.window_tokens > 0 {
        (scene.used_tokens as f32 / scene.window_tokens as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut idle_fill = PathBuilder::fill();
    let mut idle_stroke = PathBuilder::stroke(px(0.75));
    let mut lit_fill = PathBuilder::fill();
    let mut lit_stroke = PathBuilder::stroke(px(0.75));
    let mut has_idle = false;
    let mut has_lit = false;

    for r in 0..CELLS {
        for c in 0..CELLS {
            let x0 = -DIE_HALF + 12.0 + c as f32 * step + 2.0;
            let z0 = -DIE_HALF + 12.0 + r as f32 * step + 2.0;
            let x1 = x0 + step - 4.0;
            let z1 = z0 + step - 4.0;
            if x1 > -98.0 && x0 < 98.0 && z1 > -98.0 && z0 < 98.0 {
                continue;
            }
            let pts = [
                cam.project(x0, 0.5, z0),
                cam.project(x1, 0.5, z0),
                cam.project(x1, 0.5, z1),
                cam.project(x0, 0.5, z1),
            ];
            let cell_idx = r * CELLS + c;
            let lit = used_ratio > 0.0 && (cell_idx as f32 / 64.0) < used_ratio;
            if lit {
                has_lit = true;
                append_quad_subpath(&mut lit_fill, &pts);
                append_quad_subpath(&mut lit_stroke, &pts);
            } else {
                has_idle = true;
                append_quad_subpath(&mut idle_fill, &pts);
                append_quad_subpath(&mut idle_stroke, &pts);
            }
        }
    }

    if has_idle {
        if let Ok(p) = idle_fill.build() {
            window.paint_path(p, pal.die_cell_idle);
        }
        if let Ok(p) = idle_stroke.build() {
            window.paint_path(p, pal.die_cell_idle_edge);
        }
    }
    if has_lit {
        if let Ok(p) = lit_fill.build() {
            window.paint_path(p, pal.die_cell_lit);
        }
        if let Ok(p) = lit_stroke.build() {
            window.paint_path(p, pal.die_cell_lit_edge);
        }
    }
}

fn paint_substrate_bus_gauge(
    cam: &Camera3D,
    scene: &DieSceneModel,
    pal: &CtxPalette,
    window: &mut Window,
) {
    let gauge_start = -DIE_HALF + 14.0;
    let gauge_len = (DIE_HALF - 14.0) * 2.0;
    let ratio = if scene.window_tokens > 0 {
        (scene.used_tokens as f32 / scene.window_tokens as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let z = DIE_HALF - 5.0;
    paint_segment(
        cam.project(gauge_start, 1.5, z),
        cam.project(gauge_start + gauge_len, 1.5, z),
        pal.die_gauge_track,
        3.0,
        window,
    );
    if ratio > 0.0 {
        paint_segment(
            cam.project(gauge_start, 2.0, z),
            cam.project(gauge_start + gauge_len * ratio, 2.0, z),
            pal.die_gauge_fill,
            3.5,
            window,
        );
    }
    let gate_x = gauge_start + gauge_len * 0.85;
    paint_segment(
        cam.project(gate_x, 2.2, DIE_HALF - 9.0),
        cam.project(gate_x, 2.2, DIE_HALF - 1.0),
        pal.die_gauge_gate,
        2.0,
        window,
    );
}

fn paint_monoliths(
    cam: &Camera3D,
    frame: &DiePaintFrame<'_>,
    ui_font: &Font,
    hit_out: &mut Vec<DieHitRegion>,
    window: &mut Window,
    cx: &mut App,
) {
    let scene = frame.scene;
    if scene.monoliths.is_empty() {
        return;
    }
    let spacing = 54.0 + frame.explode * 20.0;
    let tower_size = 38.0;
    let half_w = tower_size * 0.5;
    let max_tok = scene.max_monolith_tokens as f32;
    let right_facing = cam.face_dots()[3] >= 0.0;

    let ext_cat = match frame.external_hover {
        Some(CtxHover::Part(k)) => Some(*k),
        _ => None,
    };
    let filter_cat = match frame.filter {
        CtxFilter::Part(k) => Some(k),
        CtxFilter::All => None,
    };
    let has_spotlight = frame.local_hover.is_some()
        || matches!(
            frame.external_hover,
            Some(CtxHover::Part(_) | CtxHover::Row(..))
        )
        || filter_cat.is_some();

    let mut order = [(0usize, 0.0f32); MAX_DIE_MONOLITHS];
    let count = scene.monoliths.len().min(MAX_DIE_MONOLITHS);
    for (idx, m) in scene.monoliths.iter().take(count).enumerate() {
        let lift = frame.lifts.get(idx).copied().unwrap_or(0.0);
        let h_norm = (m.tokens as f32 / max_tok).clamp(0.0, 1.0).powf(0.58);
        let y0 = 6.0 + lift * 22.0;
        let y1 = y0 + 26.0 + h_norm * 108.0;
        let depth = cam
            .project(
                m.grid_pos.0 * spacing,
                (y0 + y1) * 0.5,
                m.grid_pos.1 * spacing,
            )
            .depth;
        order[idx] = (idx, depth);
    }
    // 栈上画家序排序（远 -> 近），零堆分配
    order[..count].sort_by(|a, b| a.1.total_cmp(&b.1));

    for &(idx, depth) in &order[..count] {
        let m = &scene.monoliths[idx];
        let lift = frame.lifts.get(idx).copied().unwrap_or(0.0);
        let cx_w = m.grid_pos.0 * spacing;
        let cz_w = m.grid_pos.1 * spacing;
        let direct_hover = frame.local_hover == Some(idx) || m.matches_hover(frame.external_hover);
        let cat_active = ext_cat == Some(m.kind) || filter_cat == Some(m.kind);
        let dimmed = has_spotlight && !direct_hover && !cat_active;
        let highlighted = direct_hover || (ext_cat == Some(m.kind) && frame.local_hover.is_none());
        let h_norm = (m.tokens as f32 / max_tok).clamp(0.0, 1.0).powf(0.58);
        let tower_h = 26.0 + h_norm * 108.0;
        let y0 = 6.0 + lift * 22.0;
        let y1 = y0 + tower_h;
        let (x0, x1, z0, z1) = (cx_w - half_w, cx_w + half_w, cz_w - half_w, cz_w + half_w);
        let col = part_color(m.kind, frame.pal);
        let cached = m.has_cache_shield();

        if cached && !dimmed {
            let pad = 4.0;
            let ring_pts = [
                cam.project(x0 - pad, 6.4, z0 - pad),
                cam.project(x1 + pad, 6.4, z0 - pad),
                cam.project(x1 + pad, 6.4, z1 + pad),
                cam.project(x0 - pad, 6.4, z1 + pad),
            ];
            paint_quad_poly(
                &ring_pts,
                Some(frame.pal.die_cache.opacity(0.22).into()),
                Some((frame.pal.die_cache.opacity(0.85), 1.2)),
                window,
            );
        }

        let proj = paint_prism_3d(
            cam,
            &PrismSpec {
                x0,
                x1,
                y0,
                y1,
                z0,
                z1,
            },
            6.2,
            PrismPaintStyle {
                base_color: col,
                specular_color: frame.pal.die_specular,
                cache_color: frame.pal.die_cache,
                alpha: 0.88,
                highlighted,
                dimmed,
                scanlines: (tower_h / 22.0).round().clamp(2.0, 5.0) as u8,
                cached_glow: cached,
            },
            true,
            window,
        );

        // 直接悬停时顶冠向上射出体积光束信标
        if direct_hover {
            let beam_top = cam.project(cx_w, y1 + 40.0, cz_w);
            let glow_quad = [
                ProjectedVertex {
                    x: proj.top_center.x - 2.6,
                    y: proj.top_center.y,
                    depth: proj.top_center.depth,
                },
                ProjectedVertex {
                    x: proj.top_center.x + 2.6,
                    y: proj.top_center.y,
                    depth: proj.top_center.depth,
                },
                ProjectedVertex {
                    x: beam_top.x + 1.0,
                    y: beam_top.y,
                    depth: beam_top.depth,
                },
                ProjectedVertex {
                    x: beam_top.x - 1.0,
                    y: beam_top.y,
                    depth: beam_top.depth,
                },
            ];
            let beam_bg = linear_gradient(
                0.0,
                linear_color_stop(col.opacity(0.70), 0.0),
                linear_color_stop(col.opacity(0.0), 1.0),
            );
            paint_quad_poly(&glow_quad, Some(beam_bg), None, window);
            paint_segment(
                proj.top_center,
                beam_top,
                frame.pal.die_specular.opacity(0.92),
                1.2,
                window,
            );
        }

        // 顶冠数据铭牌（仅高占比晶柱或聚焦晶柱显示，保持画面克制）
        if direct_hover || (!dimmed && (m.tokens as f32) >= max_tok * 0.34) {
            let label_pt = cam.project(cx_w, y1 + if direct_hover { 24.0 } else { 11.0 }, cz_w);
            let txt = format!("{} · {}", m.display_title(cx), fmt_k(u64::from(m.tokens)));
            let txt_col = if direct_hover {
                frame.theme.fg
            } else {
                frame.theme.fg_2.opacity(0.92)
            };
            paint_canvas_label(
                &txt,
                label_pt,
                -2.0,
                if direct_hover { 10.5 } else { 9.5 },
                direct_hover,
                txt_col,
                TextAlign::Center,
                ui_font,
                window,
                cx,
            );
        }

        hit_out.push(DieHitRegion {
            index: idx,
            polys: proj.hit_polys(right_facing),
            depth,
        });
    }
}
