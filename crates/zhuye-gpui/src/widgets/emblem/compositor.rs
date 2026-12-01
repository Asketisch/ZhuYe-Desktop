//! 「烛夜 · 焰羽生花」8 分组离屏合成器与动态流焰层。

use resvg::tiny_skia::{
    FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};

use super::artwork::{DX, DY, EMBLEM_RES, GROUP_COUNT, WORLD, cached_group_pixmaps};
use super::particles::{ENERGY, draw_embers_and_stars, parse_rgb};

#[allow(clippy::too_many_arguments)]
fn composite_layer(
    canvas: &mut Pixmap,
    layer: &Pixmap,
    rot: f32,
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    pivot_x: f32,
    pivot_y: f32,
) {
    let scale = EMBLEM_RES as f32 / WORLD;
    let px = (pivot_x + DX) * scale;
    let py = pivot_y * scale;
    let xform = Transform::from_translate(px + tx * scale, py + ty * scale)
        .pre_rotate(rot.to_degrees())
        .pre_scale(sx, sy)
        .pre_translate(-px, -py);
    let paint = PixmapPaint {
        quality: FilterQuality::Nearest,
        ..Default::default()
    };
    canvas.draw_pixmap(0, 0, layer.as_ref(), &paint, xform, None);
}

fn draw_wavy_flames(canvas: &mut Pixmap, t: f32) {
    let p = ENERGY;
    let s = EMBLEM_RES as f32 / WORLD;
    let base_xform = Transform::from_scale(s, s).pre_translate(DX, DY);

    for i in 0..3 {
        let fi = i as f32;
        let phase = t * (1.28 + fi * 0.24) + fi * 2.1;
        let dx = phase.sin() * 4.0 * p;
        let dy = (phase * 0.78).cos() * 5.0 * p;
        let mut pb = PathBuilder::new();
        pb.move_to(757.0 + fi * 12.0 + dx, 680.0 - dy);
        pb.cubic_to(
            733.0 + fi * 13.0 + dx,
            604.0,
            769.0 + fi * 14.0 - dx,
            541.0 + dy,
            805.0 + fi * 19.0 + dx,
            496.0,
        );
        pb.cubic_to(
            829.0 + fi * 12.0 + dx,
            458.0,
            856.0 + dx,
            419.0 + dy,
            869.0 + fi * 3.0,
            393.0,
        );
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            let alpha = (0.07 + 0.035 * (phase * 2.0).sin()) * (0.7 + 0.3 * p);
            let rgb = match i {
                0 => (0xff, 0xeb, 0x6d),
                1 => (0xff, 0xf5, 0xac),
                _ => (0xff, 0xc6, 0x2c),
            };
            paint.set_color(parse_rgb(rgb.0, rgb.1, rgb.2, alpha));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: if i == 0 { 10.0 } else { 5.0 },
                ..Default::default()
            };
            canvas.stroke_path(&path, &paint, &stroke, base_xform, None);
        }
    }

    let cx = 767.0 + 3.0 * (t * 2.2).sin() * p;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, 650.0);
    pb.cubic_to(cx - 15.0, 624.0, cx + 8.0, 602.0, cx - 3.0, 588.0);
    pb.cubic_to(cx + 17.0, 617.0, cx + 12.0, 631.0, cx, 650.0);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        let alpha = 0.18 + 0.11 * (t * 4.1).sin().powi(2);
        paint.set_color(parse_rgb(0xff, 0xfb, 0xd0, alpha));
        paint.anti_alias = true;
        canvas.fill_path(&path, &paint, FillRule::Winding, base_xform, None);
    }
}

/// 在给定动画时间 `t`（秒）处合成一帧完整「焰羽生花」徽记像素画布。
pub fn render_emblem_pixmap_at(t: f32) -> Pixmap {
    let layers = cached_group_pixmaps();
    let mut canvas = Pixmap::new(EMBLEM_RES, EMBLEM_RES)
        .unwrap_or_else(|| Pixmap::new(1, 1).expect("minimal pixmap"));
    if layers.len() != GROUP_COUNT {
        return canvas;
    }

    let e = ENERGY;
    let slow = (t * 1.35).sin();
    let pulse = (t * 2.45).sin();
    let wing = (t * 1.05 + 0.8).sin();

    composite_layer(
        &mut canvas,
        &layers[0],
        0.0016 * slow * e,
        0.0,
        0.0,
        1.0 + 0.0015 * slow * e,
        1.0 + 0.0015 * slow * e,
        750.0,
        357.0,
    );
    composite_layer(
        &mut canvas,
        &layers[1],
        -0.0045 * wing * e,
        (t * 0.83).sin() * 2.0 * e,
        (t * 0.97).cos() * 2.0 * e,
        1.0,
        1.0,
        823.0,
        426.0,
    );
    composite_layer(
        &mut canvas,
        &layers[2],
        0.0026 * slow * e,
        (t * 1.15).sin() * 2.3 * e,
        -pulse * 1.7 * e,
        1.0 + 0.003 * slow * e,
        1.0 + 0.007 * pulse * e,
        768.0,
        685.0,
    );
    composite_layer(
        &mut canvas,
        &layers[3],
        0.0027 * (t * 0.93 + 0.5).sin() * e,
        (t * 1.3).sin() * 1.2 * e,
        (t * 0.8).sin() * 1.4 * e,
        1.0,
        1.0,
        865.0,
        352.0,
    );
    composite_layer(
        &mut canvas,
        &layers[4],
        0.0,
        0.0,
        0.0,
        1.0 + 0.004 * (t * 0.91).sin() * e,
        1.0 - 0.002 * slow * e,
        768.0,
        781.0,
    );
    composite_layer(
        &mut canvas,
        &layers[5],
        0.0021 * (t * 2.2).sin() * e,
        0.0,
        -2.0 * pulse * e,
        1.0 + 0.009 * (t * 2.0).sin() * e,
        1.0 + 0.021 * (t * 2.35).sin() * e,
        767.0,
        708.0,
    );
    draw_wavy_flames(&mut canvas, t);
    composite_layer(
        &mut canvas,
        &layers[6],
        0.0,
        0.0,
        0.0,
        1.0 + 0.003 * (t * 0.91 + 0.5).sin() * e,
        1.0,
        768.0,
        780.0,
    );
    composite_layer(
        &mut canvas,
        &layers[7],
        0.0,
        0.0,
        0.0,
        1.0,
        1.0 + 0.002 * slow * e,
        766.0,
        850.0,
    );
    draw_embers_and_stars(&mut canvas, t);
    canvas
}
