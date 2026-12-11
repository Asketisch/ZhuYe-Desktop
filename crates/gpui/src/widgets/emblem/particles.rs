//! 「烛夜 · 焰羽生花」火星粒子、花芯热尘与十字星芒渲染器。

use std::f32::consts::TAU;
use std::sync::OnceLock;

use resvg::tiny_skia::{Color, Paint, Pixmap, Transform};

use super::artwork::{DX, EMBLEM_RES, WORLD};

/// 柔和档动效幅度（对齐设计稿 ENERGY = 0.45）。
pub(super) const ENERGY: f32 = 0.45;

#[derive(Debug, Clone, Copy)]
struct StarSpec {
    x: f32,
    y: f32,
    r: f32,
    phase: f32,
}

const STARS: &[StarSpec] = &[
    StarSpec {
        x: 622.0,
        y: 238.0,
        r: 6.0,
        phase: 0.8,
    },
    StarSpec {
        x: 581.0,
        y: 289.0,
        r: 3.0,
        phase: 2.6,
    },
    StarSpec {
        x: 1017.0,
        y: 350.0,
        r: 7.0,
        phase: 4.1,
    },
    StarSpec {
        x: 975.0,
        y: 395.0,
        r: 3.0,
        phase: 0.1,
    },
    StarSpec {
        x: 522.0,
        y: 427.0,
        r: 3.0,
        phase: 3.8,
    },
    StarSpec {
        x: 591.0,
        y: 220.0,
        r: 1.0,
        phase: 2.3,
    },
];

#[derive(Debug, Clone, Copy)]
struct EmberSpec {
    x: f32,
    phase: f32,
    speed: f32,
    wobble: f32,
    side: f32,
    size: f32,
    hue: f32,
    spin: f32,
}

#[derive(Debug, Clone, Copy)]
struct WispSpec {
    phase: f32,
    x: f32,
}

/// 确定性 sin 哈希伪随机（与设计稿 `ZhuyeEmblem.tsx` 完全同构）。
pub fn deterministic_rnd(i: usize) -> f32 {
    let n = ((i as f64) * 127.1 + 78.23).sin() * 43758.5453;
    (n - n.floor()) as f32
}

fn embers_table() -> &'static Vec<EmberSpec> {
    static EMBERS: OnceLock<Vec<EmberSpec>> = OnceLock::new();
    EMBERS.get_or_init(|| {
        (0..44)
            .map(|i| EmberSpec {
                x: 618.0 + deterministic_rnd(i + 9) * 360.0,
                phase: deterministic_rnd(i + 35),
                speed: 0.75 + deterministic_rnd(i + 68) * 0.7,
                wobble: 9.0 + deterministic_rnd(i + 101) * 28.0,
                side: (deterministic_rnd(i + 127) - 0.5) * 90.0,
                size: 1.2 + deterministic_rnd(i + 181) * 3.8,
                hue: deterministic_rnd(i + 225),
                spin: deterministic_rnd(i + 315) * TAU,
            })
            .collect()
    })
}

fn wisps_table() -> &'static Vec<WispSpec> {
    static WISPS: OnceLock<Vec<WispSpec>> = OnceLock::new();
    WISPS.get_or_init(|| {
        (0..9)
            .map(|i| WispSpec {
                phase: deterministic_rnd(i + 410),
                x: 690.0 + deterministic_rnd(i + 455) * 175.0,
            })
            .collect()
    })
}

pub(super) fn parse_rgb(r: u8, g: u8, b: u8, alpha: f32) -> Color {
    Color::from_rgba8(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn fill_pixel_rect(canvas: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let s = EMBLEM_RES as f32 / WORLD;
    let rx = ((x + DX) * s).round();
    let ry = (y * s).round();
    let rw = (w * s).round().max(1.0);
    let rh = (h * s).round().max(1.0);
    if let Some(rect) = resvg::tiny_skia::Rect::from_xywh(rx, ry, rw, rh) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = false;
        canvas.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

fn fill_star(canvas: &mut Pixmap, x: f32, y: f32, r: f32, alpha: f32) {
    let s = EMBLEM_RES as f32 / WORLD;
    let cx = ((x + DX) * s).round();
    let cy = (y * s).round();
    let unit = (r * s).round().max(1.0);
    let mut paint = Paint {
        anti_alias: false,
        ..Default::default()
    };

    let bars: &[(f32, f32, f32, f32, [u8; 3])] = &[
        (
            cx - 2.0 * unit,
            cy,
            4.0 * unit + 1.0,
            unit,
            [0xff, 0xb8, 0x29],
        ),
        (
            cx,
            cy - 2.0 * unit,
            unit,
            4.0 * unit + 1.0,
            [0xff, 0xd0, 0x3e],
        ),
        (cx, cy, unit, unit, [0xff, 0xf9, 0xba]),
    ];
    for &(bx, by, bw, bh, [cr, cg, cb]) in bars {
        if let Some(rect) = resvg::tiny_skia::Rect::from_xywh(bx, by, bw, bh) {
            paint.set_color(parse_rgb(cr, cg, cb, alpha));
            canvas.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }
}

/// 在离屏画布上叠加 6 颗星芒、沿金弧巡游高光、44 颗三色火星与 9 缕花芯热尘。
pub(super) fn draw_embers_and_stars(canvas: &mut Pixmap, t: f32) {
    for st in STARS {
        let alpha = 0.42 + 0.31 * (t * 1.3 + st.phase).sin().powi(2);
        fill_star(canvas, st.x, st.y, st.r, alpha);
    }

    let h = (t * 0.09).rem_euclid(1.0);
    let theta = -3.05 + 2.72 * h;
    let hx = 746.0 + 288.0 * theta.cos();
    let hy = 364.0 + 281.0 * theta.sin();
    let glint = (std::f32::consts::PI * h).sin().max(0.0).powf(1.5);
    if glint > 0.05 {
        fill_star(canvas, hx, hy, 4.0, glint * 0.75);
        fill_pixel_rect(
            canvas,
            hx - 8.0,
            hy - 1.0,
            15.0,
            2.0,
            parse_rgb(0xff, 0xf2, 0xa1, glint * 0.46),
        );
    }

    for (i, e) in embers_table().iter().enumerate() {
        let life = (t * e.speed / 5.7 + e.phase).rem_euclid(1.0);
        let xx = e.x + (t * 0.85 + e.spin + life * 7.0).sin() * e.wobble * ENERGY + e.side * life;
        let yy = 741.0 - life * 670.0 + (t * 1.7 + e.spin).sin() * 5.0;
        let fade = (life / 0.1).min((1.0 - life) / 0.26).clamp(0.0, 1.0);
        let flicker = 0.66 + 0.34 * (t * 3.8 + e.spin + life * 9.0).sin().powi(2);
        let alpha = fade * flicker * (0.46 + 0.45 * ENERGY);
        if alpha < 0.02 {
            continue;
        }
        let rgb = if e.hue > 0.83 {
            (0xff, 0xf3, 0xa3)
        } else if e.hue > 0.45 {
            (0xff, 0xc1, 0x3e)
        } else {
            (0xff, 0x67, 0x1a)
        };
        let sz = (e.size * if e.hue > 0.94 { 1.5 } else { 1.0 }).max(2.0);
        fill_pixel_rect(
            canvas,
            xx,
            yy,
            sz,
            sz,
            parse_rgb(rgb.0, rgb.1, rgb.2, alpha),
        );
        if i % 3 == 0 {
            fill_pixel_rect(
                canvas,
                xx + 1.0,
                yy + sz * 2.5,
                sz * 0.78,
                sz * 0.78,
                parse_rgb(0xf7, 0x52, 0x0e, alpha * 0.48),
            );
            fill_pixel_rect(
                canvas,
                xx + 2.0,
                yy + sz * 5.0,
                sz * 0.55,
                sz * 0.55,
                parse_rgb(0x9c, 0x1f, 0x0b, alpha * 0.24),
            );
        }
        if i % 13 == 0 && life > 0.3 && life < 0.7 {
            fill_star(canvas, xx, yy, 2.6, alpha * 0.68);
        }
    }

    for (i, wsp) in wisps_table().iter().enumerate() {
        let life = (t * 0.25 + wsp.phase).rem_euclid(1.0);
        let x = wsp.x + (life * 8.0 + i as f32).sin() * 12.0 * ENERGY;
        let y = 673.0 - life * 410.0;
        let alpha = (std::f32::consts::PI * life).sin().max(0.0) * 0.35;
        let rgb = if i % 3 != 0 {
            (0xff, 0xac, 0x26)
        } else {
            (0xff, 0xe7, 0x72)
        };
        fill_pixel_rect(
            canvas,
            x,
            y,
            2.5,
            2.5,
            parse_rgb(rgb.0, rgb.1, rgb.2, alpha),
        );
    }
}
