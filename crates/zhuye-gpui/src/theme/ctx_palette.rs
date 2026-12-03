//! 上下文窗口分析卡专用配色调色盘（7 类目语义色板与浅/暗自适应混合）。

use gpui_kit::{Hsla, Rgba};

use crate::theme::tokens::{ZhuyeTheme, rgb_hex, rgba_u8};

/// 上下文窗口可视化与胶囊语义色板。
#[derive(Debug, Clone, PartialEq)]
pub struct CtxPalette {
    pub system: Hsla,
    pub tools: Hsla,
    pub skills: Hsla,
    pub memory: Hsla,
    pub files: Hsla,
    pub results: Hsla,
    pub chat: Hsla,
    pub ok: Hsla,
    pub ok_bg: Hsla,
    pub warn: Hsla,
    pub warn_bg: Hsla,
    pub bad: Hsla,
    pub bad_bg: Hsla,
    pub tip_bg: Hsla,
    pub tip_fg: Hsla,
    pub tip_muted: Hsla,
    pub tip_border: Hsla,
    // ── 3D 硅晶核心体块沙盘专用硬件光学语义色 ──
    pub die_stage_bg: Hsla,
    pub die_stage_bg_edge: Hsla,
    pub die_stage_border: Hsla,
    pub die_slab_base: Hsla,
    pub die_island_base: Hsla,
    pub die_cell_lit: Hsla,
    pub die_cell_lit_edge: Hsla,
    pub die_cell_idle: Hsla,
    pub die_cell_idle_edge: Hsla,
    pub die_gauge_track: Hsla,
    pub die_gauge_fill: Hsla,
    pub die_gauge_gate: Hsla,
    pub die_specular: Hsla,
    pub die_cache: Hsla,
}

impl CtxPalette {
    /// 按当前明暗主题构建上下文窗口色板。
    pub fn from_theme(is_dark: bool) -> Self {
        if is_dark {
            Self {
                system: rgb_hex(0xc4b5fd),
                tools: rgb_hex(0x7dd3fc),
                skills: rgb_hex(0x94a3b8),
                memory: rgb_hex(0xfcd34d),
                files: rgb_hex(0x6ee7b7),
                results: rgb_hex(0xfdba74),
                chat: rgb_hex(0xa5b4fc),
                ok: rgb_hex(0x4ade80),
                ok_bg: rgba_u8(74, 222, 128, 0.14),
                warn: rgb_hex(0xfbbf24),
                warn_bg: rgba_u8(251, 191, 36, 0.14),
                bad: rgb_hex(0xf87171),
                bad_bg: rgba_u8(248, 113, 113, 0.14),
                tip_bg: rgb_hex(0x17171b),
                tip_fg: rgb_hex(0xededf1),
                tip_muted: rgb_hex(0xa1a1aa),
                tip_border: rgba_u8(255, 255, 255, 0.10),
                die_stage_bg: rgb_hex(0x111524),
                die_stage_bg_edge: rgb_hex(0x06070b),
                die_stage_border: rgba_u8(255, 255, 255, 0.08),
                die_slab_base: rgb_hex(0x262e44),
                die_island_base: rgb_hex(0x3e4a6c),
                die_cell_lit: rgba_u8(99, 102, 241, 0.18),
                die_cell_lit_edge: rgba_u8(129, 140, 248, 0.36),
                die_cell_idle: rgba_u8(255, 255, 255, 0.025),
                die_cell_idle_edge: rgba_u8(255, 255, 255, 0.065),
                die_gauge_track: rgba_u8(255, 255, 255, 0.16),
                die_gauge_fill: rgb_hex(0x818cf8),
                die_gauge_gate: rgb_hex(0xfbbf24),
                die_specular: rgb_hex(0xffffff),
                die_cache: rgb_hex(0x10b981),
            }
        } else {
            Self {
                system: rgb_hex(0x8b5cf6),
                tools: rgb_hex(0x0ea5e9),
                skills: rgb_hex(0x64748b),
                memory: rgb_hex(0xf59e0b),
                files: rgb_hex(0x10b981),
                results: rgb_hex(0xea580c),
                chat: rgb_hex(0x4f46e5),
                ok: rgb_hex(0x16a34a),
                ok_bg: rgba_u8(22, 163, 74, 0.12),
                warn: rgb_hex(0xd97706),
                warn_bg: rgba_u8(217, 119, 6, 0.12),
                bad: rgb_hex(0xdc2626),
                bad_bg: rgba_u8(220, 38, 38, 0.12),
                tip_bg: rgb_hex(0x17171b),
                tip_fg: rgb_hex(0xededf1),
                tip_muted: rgb_hex(0xa1a1aa),
                tip_border: rgba_u8(255, 255, 255, 0.10),
                die_stage_bg: rgb_hex(0xebeff6),
                die_stage_bg_edge: rgb_hex(0xd8e0ec),
                die_stage_border: rgba_u8(15, 23, 42, 0.12),
                die_slab_base: rgb_hex(0x334155),
                die_island_base: rgb_hex(0x475569),
                die_cell_lit: rgba_u8(79, 70, 229, 0.22),
                die_cell_lit_edge: rgba_u8(79, 70, 229, 0.44),
                die_cell_idle: rgba_u8(255, 255, 255, 0.10),
                die_cell_idle_edge: rgba_u8(255, 255, 255, 0.22),
                die_gauge_track: rgba_u8(255, 255, 255, 0.28),
                die_gauge_fill: rgb_hex(0x6366f1),
                die_gauge_gate: rgb_hex(0xd97706),
                die_specular: rgba_u8(255, 255, 255, 0.90),
                die_cache: rgb_hex(0x10b981),
            }
        }
    }
}

/// 在 sRGB 空间调亮颜色（累加 `delta / 255` 通道亮度，用于 3D 顶面与迎光棱边）。
#[inline]
pub fn brighten_hsla(col: Hsla, delta: f32) -> Hsla {
    let mut rgba: Rgba = col.into();
    let d = delta / 255.0;
    rgba.r = (rgba.r + d).min(1.0);
    rgba.g = (rgba.g + d).min(1.0);
    rgba.b = (rgba.b + d).min(1.0);
    rgba.into()
}

/// 在 sRGB 空间压暗颜色（乘以 `factor`，用于 3D 侧壁与背阴面折射着色）。
#[inline]
pub fn darken_hsla(col: Hsla, factor: f32) -> Hsla {
    let mut rgba: Rgba = col.into();
    let f = factor.clamp(0.0, 1.0);
    rgba.r *= f;
    rgba.g *= f;
    rgba.b *= f;
    rgba.into()
}

/// 在 sRGB 空间按比例 `weight`（0..1）将 `fg` 混入 `bg`（对齐 CSS `color-mix(in srgb, fg weight, bg)`）。
pub fn mix_srgb(fg: Hsla, bg: Hsla, weight: f32) -> Hsla {
    let w = weight.clamp(0.0, 1.0);
    let a: Rgba = fg.into();
    let b: Rgba = bg.into();
    Rgba {
        r: b.r * (1.0 - w) + a.r * w,
        g: b.g * (1.0 - w) + a.g * w,
        b: b.b * (1.0 - w) + a.b * w,
        a: b.a * (1.0 - w) + a.a * w,
    }
    .into()
}

impl ZhuyeTheme {
    /// 获取上下文窗口分解视图专用色板。
    pub fn ctx_palette(&self) -> CtxPalette {
        CtxPalette::from_theme(self.is_dark)
    }
}
