//! 烛夜设计系统语义 Token 引擎（1:1 映射 `src/render/styles/tokens.css`）。
//!
//! 收敛暗色 / 亮色 Warm Graphite 调色盘、单色语义开关（`semantic == false`）、
//! 字号缩放（`font_scale`）、紧凑密度、毛玻璃透明度与公共布局尺寸常量，
//! 并负责将调色盘投影到 `gpui_kit::component::theme::ThemeColor`。

use gpui_kit::component::theme::ThemeColor;
use gpui_kit::{Hsla, Rgba};
use serde::{Deserialize, Serialize};

/// 标题栏高度（逻辑像素，对齐 `--titlebar-height: 38px`）。
pub const TITLEBAR_HEIGHT: f32 = 38.0;
/// macOS 左侧红绿灯安全留白（对齐 `--traffic-light-gutter: 80px`）。
pub const TRAFFIC_LIGHT_GUTTER: f32 = 80.0;
/// 工作区侧栏默认宽度（对齐 `--workspace-sidebar-width: 258px`）。
pub const SIDEBAR_WIDTH: f32 = 258.0;

/// 圆角层级（逻辑像素，对齐 `--radius-*`）。
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;
pub const RADIUS_XL: f32 = 18.0;

/// 主题外观偏好三态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemePreference {
    /// 从偏好字符串解析（未知值回落 `System`）。
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    /// 序列化键值（对齐前端旧存储 `zhuye-theme`）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
}

/// 消息与列表紧凑密度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompactDensity {
    #[default]
    Comfortable,
    Compact,
}

/// 活动栏展示模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActivityBarMode {
    #[default]
    Simple,
    Full,
}

/// 顶层 UI 外观与交互偏好（对齐 `zhuye.uiprefs.v1`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiPrefs {
    pub reduce_transparency: bool,
    pub chat_diff_split: bool,
    pub font_scale: f32,
    pub compact_density: CompactDensity,
    pub surface_opacity: f32,
    pub background_image: String,
    pub background_image_opacity: f32,
    pub activity_bar_mode: ActivityBarMode,
    pub send_on_enter: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            reduce_transparency: false,
            chat_diff_split: false,
            font_scale: 1.0,
            compact_density: CompactDensity::Comfortable,
            surface_opacity: 1.0,
            background_image: String::new(),
            background_image_opacity: 0.35,
            activity_bar_mode: ActivityBarMode::Simple,
            send_on_enter: true,
        }
    }
}

impl UiPrefs {
    /// 对越界字段执行归一与钳制，确保反序列化脏数据不破坏布局。
    pub fn normalized(mut self) -> Self {
        self.font_scale = if self.font_scale.is_finite() {
            self.font_scale.clamp(0.85, 1.2)
        } else {
            1.0
        };
        self.surface_opacity = if self.surface_opacity.is_finite() {
            self.surface_opacity.clamp(0.5, 1.0)
        } else {
            1.0
        };
        self.background_image_opacity = if self.background_image_opacity.is_finite() {
            self.background_image_opacity.clamp(0.0, 1.0)
        } else {
            0.35
        };
        let trimmed = self.background_image.trim();
        self.background_image = if trimmed.is_empty() {
            String::new()
        } else {
            trimmed.to_string()
        };
        self
    }
}

/// 解析 24 位 RGB 十六进制颜色为 `Hsla`。
pub fn rgb_hex(hex: u32) -> Hsla {
    rgba_u8(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
        1.0,
    )
}

/// 解析 RGBA（8 位通道 + 0..1 透明度）为 `Hsla`。
pub fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
    .into()
}

/// 烛夜运行时完整设计 token 集合（按当前深浅与语义开关解析完成）。
#[derive(Debug, Clone, PartialEq)]
pub struct ZhuyeTheme {
    pub is_dark: bool,
    pub semantic: bool,
    pub bg: Hsla,
    pub bg_2: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub surface_3: Hsla,
    pub line: Hsla,
    pub line_2: Hsla,
    pub line_3: Hsla,
    pub fg: Hsla,
    pub fg_2: Hsla,
    pub fg_3: Hsla,
    pub fg_4: Hsla,
    pub fill: Hsla,
    pub fill_2: Hsla,
    pub white: Hsla,
    pub on_white: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_active: Hsla,
    pub accent_bg: Hsla,
    pub accent_line: Hsla,
    pub accent_soft: Hsla,
    pub ok: Hsla,
    pub ok_bg: Hsla,
    pub warn: Hsla,
    pub warn_bg: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub diff_add_fg: Hsla,
    pub diff_del_fg: Hsla,
    pub diff_add_bg: Hsla,
    pub diff_del_bg: Hsla,
    pub term_bg: Hsla,
    pub term_fg: Hsla,
    pub term_line: Hsla,
    pub fs_xs: f32,
    pub fs_sm: f32,
    pub fs_md: f32,
    pub fs_base: f32,
    pub fs_lg: f32,
    pub fs_xl: f32,
    pub fs_2xl: f32,
    pub fs_3xl: f32,
    pub fs_4xl: f32,
    pub compact: bool,
}

impl ZhuyeTheme {
    /// 根据深浅模式、语义染色开关与 UI 偏好构造解析后的 token。
    pub fn from_mode(is_dark: bool, semantic: bool, prefs: &UiPrefs) -> Self {
        let prefs = prefs.clone().normalized();
        let scale = prefs.font_scale;
        let alpha = if prefs.reduce_transparency {
            1.0
        } else {
            prefs.surface_opacity
        };
        let with_opacity = |mut c: Hsla| -> Hsla {
            c.a *= alpha;
            c
        };

        let mut theme = if is_dark {
            Self {
                is_dark: true,
                semantic,
                bg: rgb_hex(0x1a1a1a),
                bg_2: with_opacity(rgb_hex(0x232322)),
                surface: with_opacity(rgb_hex(0x242423)),
                surface_2: with_opacity(rgb_hex(0x2b2b2a)),
                surface_3: with_opacity(rgb_hex(0x333332)),
                line: rgb_hex(0x3a3a39),
                line_2: rgb_hex(0x454544),
                line_3: rgb_hex(0x525251),
                fg: rgb_hex(0xf2f0ec),
                fg_2: rgb_hex(0xc4c2bc),
                fg_3: rgb_hex(0xa8a69f),
                fg_4: rgb_hex(0x85847e),
                fill: rgb_hex(0x323231),
                fill_2: rgb_hex(0x3d3d3b),
                white: rgb_hex(0xf7f5f1),
                on_white: rgb_hex(0x1b1a17),
                accent: rgb_hex(0xe8b46b),
                accent_hover: rgb_hex(0xefbe7d),
                accent_active: rgb_hex(0xd29d55),
                accent_bg: rgb_hex(0x3a2f1e),
                accent_line: rgb_hex(0x6b5238),
                accent_soft: rgba_u8(232, 180, 107, 0.14),
                ok: rgb_hex(0x9aaa93),
                ok_bg: rgb_hex(0x252c23),
                warn: rgb_hex(0xd1783c),
                warn_bg: rgb_hex(0x352519),
                danger: rgb_hex(0xb77e78),
                danger_bg: rgb_hex(0x342423),
                diff_add_fg: rgb_hex(0xa9bda2),
                diff_del_fg: rgb_hex(0xc9948d),
                diff_add_bg: rgba_u8(154, 170, 147, 0.08),
                diff_del_bg: rgba_u8(183, 126, 120, 0.08),
                term_bg: rgb_hex(0x191918),
                term_fg: rgb_hex(0xd6d3cc),
                term_line: rgb_hex(0x2d2d2b),
                fs_xs: 11.0 * scale,
                fs_sm: 12.0 * scale,
                fs_md: 13.0 * scale,
                fs_base: 14.0 * scale,
                fs_lg: 16.0 * scale,
                fs_xl: 18.0 * scale,
                fs_2xl: 22.0 * scale,
                fs_3xl: 27.0 * scale,
                fs_4xl: 36.0 * scale,
                compact: prefs.compact_density == CompactDensity::Compact,
            }
        } else {
            Self {
                is_dark: false,
                semantic,
                bg: rgb_hex(0xf2f1ee),
                bg_2: with_opacity(rgb_hex(0xe8e6e2)),
                surface: with_opacity(rgb_hex(0xf8f7f4)),
                surface_2: with_opacity(rgb_hex(0xfdfcfb)),
                surface_3: with_opacity(rgb_hex(0xeeece8)),
                line: rgb_hex(0xd9d6d0),
                line_2: rgb_hex(0xcdc9c2),
                line_3: rgb_hex(0xbab6ae),
                fg: rgb_hex(0x171614),
                fg_2: rgb_hex(0x2f2d29),
                fg_3: rgb_hex(0x45433e),
                fg_4: rgb_hex(0x65625b),
                fill: rgb_hex(0xe2dfd9),
                fill_2: rgb_hex(0xd5d1c9),
                white: rgb_hex(0x1e1b16),
                on_white: rgb_hex(0xfaf7f1),
                accent: rgb_hex(0x94601d),
                accent_hover: rgb_hex(0xa86f24),
                accent_active: rgb_hex(0x7d4f16),
                accent_bg: rgb_hex(0xf4e8d5),
                accent_line: rgb_hex(0xe5d0af),
                accent_soft: rgba_u8(148, 96, 29, 0.14),
                ok: rgb_hex(0x55765a),
                ok_bg: rgba_u8(85, 118, 90, 0.12),
                warn: rgb_hex(0xb06a24),
                warn_bg: rgba_u8(176, 106, 36, 0.12),
                danger: rgb_hex(0x9c5a53),
                danger_bg: rgba_u8(156, 90, 83, 0.12),
                diff_add_fg: rgb_hex(0x3f5c43),
                diff_del_fg: rgb_hex(0x8a4f49),
                diff_add_bg: rgba_u8(85, 118, 90, 0.12),
                diff_del_bg: rgba_u8(156, 90, 83, 0.12),
                term_bg: rgb_hex(0xebebe6),
                term_fg: rgb_hex(0x26251f),
                term_line: rgb_hex(0xd4d2ca),
                fs_xs: 11.0 * scale,
                fs_sm: 12.0 * scale,
                fs_md: 13.0 * scale,
                fs_base: 14.0 * scale,
                fs_lg: 16.0 * scale,
                fs_xl: 18.0 * scale,
                fs_2xl: 22.0 * scale,
                fs_3xl: 27.0 * scale,
                fs_4xl: 36.0 * scale,
                compact: prefs.compact_density == CompactDensity::Compact,
            }
        };

        if !semantic {
            if is_dark {
                let mono = rgb_hex(0x8c8a84);
                let mono_fg = rgb_hex(0xa8a69f);
                theme.ok = mono;
                theme.warn = mono;
                theme.danger = mono;
                theme.ok_bg = rgba_u8(140, 138, 132, 0.12);
                theme.warn_bg = rgba_u8(140, 138, 132, 0.12);
                theme.danger_bg = rgba_u8(140, 138, 132, 0.12);
                theme.diff_add_fg = mono_fg;
                theme.diff_del_fg = mono_fg;
                theme.diff_add_bg = rgba_u8(140, 138, 132, 0.08);
                theme.diff_del_bg = rgba_u8(140, 138, 132, 0.08);
            } else {
                let mono = rgb_hex(0x6d6b64);
                let mono_fg = rgb_hex(0x45433e);
                theme.ok = mono;
                theme.warn = mono;
                theme.danger = mono;
                theme.ok_bg = rgba_u8(109, 107, 100, 0.10);
                theme.warn_bg = rgba_u8(109, 107, 100, 0.10);
                theme.danger_bg = rgba_u8(109, 107, 100, 0.10);
                theme.diff_add_fg = mono_fg;
                theme.diff_del_fg = mono_fg;
                theme.diff_add_bg = rgba_u8(109, 107, 100, 0.08);
                theme.diff_del_bg = rgba_u8(109, 107, 100, 0.08);
            }
        }
        theme
    }

    /// 将烛夜 Warm Graphite 调色盘写入 `gpui-component` 的 `ThemeColor`。
    pub fn apply_to_gpui_colors(&self, c: &mut ThemeColor) {
        c.background = self.bg;
        c.foreground = self.fg;
        c.border = self.line;
        c.muted = self.fill;
        c.muted_foreground = self.fg_3;

        c.accent = self.accent_bg;
        c.accent_foreground = self.fg;
        c.primary = self.accent;
        c.primary_hover = self.accent_hover;
        c.primary_active = self.accent_active;
        c.primary_foreground = self.on_white;
        c.secondary = self.surface_2;
        c.secondary_hover = self.surface_3;
        c.secondary_active = self.fill_2;
        c.secondary_foreground = self.fg;

        c.button = self.surface_2;
        c.button_hover = self.surface_3;
        c.button_active = self.fill_2;
        c.button_foreground = self.fg;
        c.button_primary = self.accent;
        c.button_primary_hover = self.accent_hover;
        c.button_primary_active = self.accent_active;
        c.button_primary_foreground = self.on_white;
        c.button_secondary = self.fill;
        c.button_secondary_hover = self.fill_2;
        c.button_secondary_active = self.line_2;
        c.button_secondary_foreground = self.fg;
        c.button_danger = self.danger;
        c.button_danger_hover = self.danger;
        c.button_danger_active = self.danger;
        c.button_danger_foreground = self.white;

        c.input = self.surface_2;
        c.caret = self.accent;
        c.ring = self.accent;
        c.selection = self.accent_soft;
        c.popover = self.surface_2;
        c.popover_foreground = self.fg;
        c.accordion = self.surface;
        c.group_box = self.surface;
        c.group_box_foreground = self.fg;
        c.description_list_label = self.bg_2;
        c.description_list_label_foreground = self.fg_3;

        c.sidebar = self.bg_2;
        c.sidebar_foreground = self.fg;
        c.sidebar_border = self.line;
        c.sidebar_accent = self.fill;
        c.sidebar_accent_foreground = self.fg;
        c.sidebar_primary = self.accent;
        c.sidebar_primary_foreground = self.on_white;

        c.tab_bar = self.bg_2;
        c.tab_bar_segmented = self.surface;
        c.tab = self.bg_2;
        c.tab_foreground = self.fg_3;
        c.tab_active = self.surface_2;
        c.tab_active_foreground = self.fg;

        c.list = self.bg;
        c.list_even = self.bg_2;
        c.list_head = self.surface;
        c.list_hover = self.fill;
        c.list_active = self.accent_bg;
        c.list_active_border = self.accent_line;
        c.list_highlight_foreground = self.fg;

        c.table = self.surface;
        c.table_even = self.bg_2;
        c.table_head = self.surface_2;
        c.table_head_foreground = self.fg_3;
        c.table_foot = self.surface_2;
        c.table_foot_foreground = self.fg_3;
        c.table_hover = self.fill;
        c.table_active = self.accent_bg;
        c.table_active_border = self.accent_line;
        c.table_row_border = self.line;

        c.title_bar = self.bg_2;
        c.title_bar_border = self.line;
        c.status_bar = self.bg_2;
        c.status_bar_border = self.line;

        c.scrollbar = self.bg;
        c.scrollbar_thumb = self.line_2;
        c.scrollbar_thumb_hover = self.line_3;

        c.danger = self.danger;
        c.danger_hover = self.danger;
        c.danger_active = self.danger;
        c.danger_foreground = self.white;
        c.success = self.ok;
        c.success_hover = self.ok;
        c.success_active = self.ok;
        c.success_foreground = self.on_white;
        c.warning = self.warn;
        c.warning_hover = self.warn;
        c.warning_active = self.warn;
        c.warning_foreground = self.on_white;
        c.info = self.accent;
        c.info_hover = self.accent_hover;
        c.info_active = self.accent_active;
        c.info_foreground = self.on_white;

        c.link = self.accent;
        c.link_hover = self.accent_hover;
        c.link_active = self.accent_active;
        c.progress_bar = self.accent;
        c.slider_bar = self.accent;
        c.slider_thumb = self.white;
        c.switch = self.fill_2;
        c.switch_thumb = self.white;
        c.skeleton = self.fill;
        c.drag_border = self.accent;
        c.drop_target = self.accent_soft;
        c.overlay = rgba_u8(0, 0, 0, if self.is_dark { 0.55 } else { 0.35 });
    }
}
