//! 3D 硅晶核心体块沙盘纯数学投影矩阵、画家深度排序与批量光学棱柱光栅辅助。
//!
//! 全流程零外部 3D 依赖、零逐帧堆分配，直接面向 `gpui_kit::PathBuilder` 与 `linear_gradient`。

use gpui_kit::{
    App, Background, Font, Hsla, PathBuilder, Pixels, Point, SharedString, TextAlign, TextRun,
    Window, linear_color_stop, linear_gradient, point, px,
};

use crate::theme::ctx_palette::{brighten_hsla, darken_hsla};

/// 三维正交-微透视摄像机。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3D {
    pub yaw: f32,
    pub pitch: f32,
    pub cx: f32,
    pub cy: f32,
    pub scale: f32,
}

/// 投影后的二维屏幕顶点与沿相机前向的深度（`depth` 越大表示越靠近观察者）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProjectedVertex {
    pub x: f32,
    pub y: f32,
    pub depth: f32,
}

impl ProjectedVertex {
    #[inline]
    pub fn into_point(self) -> Point<Pixels> {
        point(px(self.x), px(self.y))
    }
}

/// 轴对齐三维长方体世界坐标定义（`x0 < x1, y0 < y1, z0 < z1`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrismSpec {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub z0: f32,
    pub z1: f32,
}

/// 投影后的 8 顶点及外包围、顶面中心与平均前向深度。
#[derive(Debug, Clone, Copy)]
pub struct PrismProjection {
    /// `[bbl, bbr, btr, btl, fbl, fbr, ftr, ftl]`
    pub verts: [ProjectedVertex; 8],
    pub top_center: ProjectedVertex,
    pub center_depth: f32,
}

impl PrismProjection {
    /// 取指定面的 4 个投影顶点索引：`0=Back, 1=Bottom, 2=Left, 3=Right, 4=Front, 5=Top`。
    #[inline]
    pub fn face_quad(&self, face_idx: usize) -> [ProjectedVertex; 4] {
        const IDX: [[usize; 4]; 6] = [
            [0, 1, 2, 3], // Back (-Z)
            [0, 1, 5, 4], // Bottom (-Y)
            [0, 4, 7, 3], // Left (-X)
            [5, 1, 2, 6], // Right (+X)
            [4, 5, 6, 7], // Front (+Z)
            [3, 2, 6, 7], // Top (+Y)
        ];
        let [a, b, c, d] = IDX[face_idx];
        [self.verts[a], self.verts[b], self.verts[c], self.verts[d]]
    }

    /// 供鼠标拾取的 3 个优先可视面（`Top`, `Front`, 以及随偏航朝向的 `Right`/`Left`）。
    #[inline]
    pub fn hit_polys(&self, right_facing: bool) -> [[ProjectedVertex; 4]; 3] {
        [
            self.face_quad(5),
            self.face_quad(4),
            self.face_quad(if right_facing { 3 } else { 2 }),
        ]
    }
}

/// 单枚光学晶柱渲染参数（不含堆分配字符串）。
#[derive(Debug, Clone, Copy)]
pub struct PrismPaintStyle {
    pub base_color: Hsla,
    pub specular_color: Hsla,
    pub cache_color: Hsla,
    pub alpha: f32,
    pub highlighted: bool,
    pub dimmed: bool,
    pub scanlines: u8,
    pub cached_glow: bool,
}

impl Camera3D {
    #[inline]
    pub fn project(&self, x: f32, y: f32, z: f32) -> ProjectedVertex {
        let (sin_y, cos_y) = self.yaw.sin_cos();
        let (sin_p, cos_p) = self.pitch.sin_cos();
        let rx = x * cos_y - z * sin_y;
        let rz = x * sin_y + z * cos_y;
        let ry = y * cos_p - rz * sin_p;
        // 越靠近高位斜上方观察者，`depth` 越正；画家排序按升序绘制（远 -> 近）。
        let depth = y * sin_p + rz * cos_p;
        let persp = 1.0 / (1.0 - depth * 0.00042).clamp(0.45, 2.2);
        ProjectedVertex {
            x: self.cx + rx * self.scale * persp,
            y: self.cy - ry * self.scale * persp,
            depth,
        }
    }

    /// 投影长方体全部 8 顶点，栈上完成无堆分配。
    pub fn project_prism(&self, b: &PrismSpec) -> PrismProjection {
        let verts = [
            self.project(b.x0, b.y0, b.z0),
            self.project(b.x1, b.y0, b.z0),
            self.project(b.x1, b.y1, b.z0),
            self.project(b.x0, b.y1, b.z0),
            self.project(b.x0, b.y0, b.z1),
            self.project(b.x1, b.y0, b.z1),
            self.project(b.x1, b.y1, b.z1),
            self.project(b.x0, b.y1, b.z1),
        ];
        let mut sum_d = 0.0f32;
        for v in &verts {
            sum_d += v.depth;
        }
        PrismProjection {
            verts,
            top_center: self.project((b.x0 + b.x1) * 0.5, b.y1, (b.z0 + b.z1) * 0.5),
            center_depth: sum_d * 0.125,
        }
    }

    /// 返回当前相机视角下各朝向面的面向符号（`> 0.0` 表示朝向观察者）。
    #[inline]
    pub fn face_dots(&self) -> [f32; 6] {
        let (sin_y, cos_y) = self.yaw.sin_cos();
        let (sin_p, cos_p) = self.pitch.sin_cos();
        [
            -cos_y * cos_p, // Back (-Z)
            -sin_p,         // Bottom (-Y)
            -sin_y * cos_p, // Left (-X)
            sin_y * cos_p,  // Right (+X)
            cos_y * cos_p,  // Front (+Z)
            sin_p,          // Top (+Y)
        ]
    }
}

/// 射线法判断屏幕点 `(px, py)` 是否落在投影四边形内（零分配）。
#[inline]
pub fn point_in_quad(mx: f32, my: f32, pts: &[ProjectedVertex; 4]) -> bool {
    let mut inside = false;
    let mut j = 3;
    for i in 0..4 {
        let (xi, yi) = (pts[i].x, pts[i].y);
        let (xj, yj) = (pts[j].x, pts[j].y);
        let dy = yj - yi;
        if (yi > my) != (yj > my) && mx < ((xj - xi) * (my - yi)) / (dy + 1e-6) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 将单个投影四边形追加到已有 `PathBuilder`（供纳米单元阵列合批提交，显著减少 draw call）。
#[inline]
pub fn append_quad_subpath(builder: &mut PathBuilder, pts: &[ProjectedVertex; 4]) {
    builder.move_to(pts[0].into_point());
    builder.line_to(pts[1].into_point());
    builder.line_to(pts[2].into_point());
    builder.line_to(pts[3].into_point());
    builder.close();
}

/// 填充并可选描边一个闭合四边形路径。
pub fn paint_quad_poly(
    pts: &[ProjectedVertex; 4],
    fill: Option<Background>,
    stroke: Option<(Hsla, f32)>,
    window: &mut Window,
) {
    if let Some(bg) = fill {
        let mut pb = PathBuilder::fill();
        append_quad_subpath(&mut pb, pts);
        if let Ok(path) = pb.build() {
            window.paint_path(path, bg);
        }
    }
    if let Some((col, width)) = stroke {
        let mut pb = PathBuilder::stroke(px(width));
        append_quad_subpath(&mut pb, pts);
        if let Ok(path) = pb.build() {
            window.paint_path(path, col);
        }
    }
}

/// 绘制单一线段。
#[inline]
pub fn paint_segment(
    p0: ProjectedVertex,
    p1: ProjectedVertex,
    color: Hsla,
    width: f32,
    window: &mut Window,
) {
    let mut pb = PathBuilder::stroke(px(width));
    pb.move_to(p0.into_point());
    pb.line_to(p1.into_point());
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

/// 绘制半透明光学石英长方体（接触光晕 + 画家序 6 面折射渐变 + 合批蚀刻扫描纹 + 顶棱镜高光）。
pub fn paint_prism_3d(
    cam: &Camera3D,
    box_spec: &PrismSpec,
    floor_y: f32,
    style: PrismPaintStyle,
    draw_shadow: bool,
    window: &mut Window,
) -> PrismProjection {
    let proj = cam.project_prism(box_spec);
    let dots = cam.face_dots();
    let mult = if style.dimmed {
        0.22
    } else if style.highlighted {
        1.18
    } else {
        1.0
    };
    let base_a = style.alpha * mult;

    // 1. 底座接触环境光晕（Floor Contact Glow）
    if draw_shadow && !style.dimmed {
        let pad = if style.highlighted { 4.5 } else { 2.0 };
        let shadow_pts = [
            cam.project(box_spec.x0 - pad, floor_y, box_spec.z0 - pad),
            cam.project(box_spec.x1 + pad, floor_y, box_spec.z0 - pad),
            cam.project(box_spec.x1 + pad, floor_y, box_spec.z1 + pad),
            cam.project(box_spec.x0 - pad, floor_y, box_spec.z1 + pad),
        ];
        let (fill_c, edge_c) = if style.cached_glow {
            (
                style
                    .cache_color
                    .opacity(if style.highlighted { 0.32 } else { 0.16 }),
                Some((style.cache_color.opacity(0.55), 1.0)),
            )
        } else {
            (
                style
                    .base_color
                    .opacity(if style.highlighted { 0.28 } else { 0.12 }),
                None,
            )
        };
        paint_quad_poly(&shadow_pts, Some(fill_c.into()), edge_c, window);
    }

    // 2. 栈上计算 6 面中心深度并按远到近（depth 升序）排序
    let light = brighten_hsla(
        style.base_color,
        if style.highlighted { 66.0 } else { 40.0 },
    );
    let side = darken_hsla(
        style.base_color,
        if style.highlighted { 0.88 } else { 0.72 },
    );
    let back = darken_hsla(style.base_color, 0.45);

    let mut order: [(usize, f32); 6] = [(0, 0.0); 6];
    for (idx, item) in order.iter_mut().enumerate() {
        let q = proj.face_quad(idx);
        let avg = (q[0].depth + q[1].depth + q[2].depth + q[3].depth) * 0.25;
        *item = (idx, avg);
    }
    order.sort_by(|a, b| a.1.total_cmp(&b.1));

    for &(fidx, _) in &order {
        let pts = proj.face_quad(fidx);
        let facing = dots[fidx] > 0.0;
        let (fill_bg, stroke_col, stroke_w) = match fidx {
            // Back / Bottom 保持轻微透光背影
            0 => (
                back.opacity(0.16 * mult).into(),
                style.base_color.opacity(0.20 * mult),
                0.85,
            ),
            1 => (
                back.opacity(0.18 * mult).into(),
                style.base_color.opacity(0.20 * mult),
                0.85,
            ),
            // Left (-X)
            2 => (
                side.opacity((if facing { 0.40 } else { 0.24 }) * base_a)
                    .into(),
                light.opacity((if facing { 0.56 } else { 0.28 }) * mult),
                0.9,
            ),
            // Right (+X)
            3 => (
                side.opacity((if facing { 0.48 } else { 0.26 }) * base_a)
                    .into(),
                light.opacity((if facing { 0.62 } else { 0.30 }) * mult),
                0.95,
            ),
            // Front (+Z) 使用垂直线性玻璃渐变展现顶部高透折射
            4 => {
                let top_g = light.opacity((if style.highlighted { 0.64 } else { 0.44 }) * base_a);
                let bot_g = side.opacity((if style.highlighted { 0.28 } else { 0.16 }) * base_a);
                let grad = linear_gradient(
                    180.0,
                    linear_color_stop(top_g, 0.0),
                    linear_color_stop(bot_g, 1.0),
                );
                let rim = light.opacity((if style.highlighted { 0.94 } else { 0.68 }) * mult);
                (grad, rim, if style.highlighted { 1.4 } else { 1.0 })
            }
            // Top (+Y)
            _ => (
                light
                    .opacity((if style.highlighted { 0.62 } else { 0.44 }) * base_a)
                    .into(),
                if style.highlighted {
                    style.specular_color.opacity(0.95)
                } else {
                    light.opacity(0.86 * mult)
                },
                if style.highlighted { 1.5 } else { 0.95 },
            ),
        };
        paint_quad_poly(&pts, Some(fill_bg), Some((stroke_col, stroke_w)), window);
    }

    // 3. 合批内部激光蚀刻扫描纹（单 Draw Call 覆盖全部面向正/右侧水平切片）
    if !style.dimmed && style.scanlines > 0 && (box_spec.y1 - box_spec.y0) > 8.0 {
        let mut scan_pb = PathBuilder::stroke(px(0.75));
        let count = style.scanlines;
        let show_front = dots[4] > 0.08;
        let show_right = dots[3] > 0.08;
        let show_left = dots[2] > 0.08;
        for s in 1..=count {
            let t = s as f32 / (count + 1) as f32;
            let ly = box_spec.y0 + (box_spec.y1 - box_spec.y0) * t;
            if show_front {
                scan_pb.move_to(cam.project(box_spec.x0 + 2.0, ly, box_spec.z1).into_point());
                scan_pb.line_to(cam.project(box_spec.x1 - 2.0, ly, box_spec.z1).into_point());
            }
            if show_right {
                scan_pb.move_to(cam.project(box_spec.x1, ly, box_spec.z0 + 2.0).into_point());
                scan_pb.line_to(cam.project(box_spec.x1, ly, box_spec.z1 - 2.0).into_point());
            } else if show_left {
                scan_pb.move_to(cam.project(box_spec.x0, ly, box_spec.z0 + 2.0).into_point());
                scan_pb.line_to(cam.project(box_spec.x0, ly, box_spec.z1 - 2.0).into_point());
            }
        }
        if let Ok(path) = scan_pb.build() {
            let col = light.opacity(if style.highlighted { 0.34 } else { 0.16 });
            window.paint_path(path, col);
        }
    }

    // 4. 顶面镜面反射高光脊（自适应所有面向观察者的顶棱）
    if !style.dimmed && dots[5] > 0.0 {
        let crown_col = if style.highlighted {
            style.specular_color
        } else {
            style.specular_color.opacity(0.68)
        };
        let crown_w = if style.highlighted { 1.8 } else { 1.1 };
        let mut crown_pb = PathBuilder::stroke(px(crown_w));
        if dots[4] > 0.0 {
            crown_pb.move_to(proj.verts[7].into_point());
            crown_pb.line_to(proj.verts[6].into_point());
        }
        if dots[3] > 0.0 {
            crown_pb.move_to(proj.verts[6].into_point());
            crown_pb.line_to(proj.verts[2].into_point());
        }
        if dots[2] > 0.0 {
            crown_pb.move_to(proj.verts[3].into_point());
            crown_pb.line_to(proj.verts[7].into_point());
        }
        if dots[0] > 0.0 {
            crown_pb.move_to(proj.verts[3].into_point());
            crown_pb.line_to(proj.verts[2].into_point());
        }
        if let Ok(path) = crown_pb.build() {
            window.paint_path(path, crown_col);
        }
    }

    proj
}

/// 绘制单行居中或对齐的三维悬浮铭牌（使用 `window.text_system().shape_line` 原生排版）。
#[allow(clippy::too_many_arguments)]
pub fn paint_canvas_label(
    text: &str,
    anchor: ProjectedVertex,
    offset_y: f32,
    font_size: f32,
    bold: bool,
    color: Hsla,
    align: TextAlign,
    base_font: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    if text.is_empty() {
        return;
    }
    let mut font = base_font.clone();
    if bold {
        font = font.bold();
    }
    let len = text.len();
    let run = TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_line(
        SharedString::from(text.to_string()),
        px(font_size),
        &[run],
        None,
    );
    let w = shaped.width.as_f32();
    let x = match align {
        TextAlign::Left => anchor.x,
        TextAlign::Right => anchor.x - w,
        TextAlign::Center => anchor.x - w * 0.5,
    };
    let origin = point(px(x), px(anchor.y + offset_y - font_size * 0.55));
    let _ = shaped.paint(
        origin,
        px(font_size + 3.0),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}
