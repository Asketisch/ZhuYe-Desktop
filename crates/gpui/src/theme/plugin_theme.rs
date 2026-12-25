//! 社区插件主题色板（`themes/*.toml`）解析与 `ZhuyeTheme` 覆盖器。

use gpui_kit::Hsla;
use zhuye_plugin_api::{LoadedThemePack, ThemeAppearance, ThemePaletteFile};

use super::tokens::{ZhuyeTheme, rgba_u8};

/// 解析 `#RGB` / `#RRGGBB` / `#RRGGBBAA` 为 GPUI `Hsla`（非法串返回 `None`）。
pub fn parse_hex_color(raw: &str) -> Option<Hsla> {
    let hex = raw.trim().strip_prefix('#')?;
    // 防止多字节 UTF-8 字符串（如 `#中` 字节长度为 3）在下方按字节切片时触发 char-boundary panic。
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(rgba_u8(r, g, b, 1.0))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(rgba_u8(r, g, b, 1.0))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()? as f32 / 255.0;
            Some(rgba_u8(r, g, b, a))
        }
        _ => None,
    }
}

/// 从基础调色盘叠加社区主题槽位覆写（未声明槽位自动继承 Warm Graphite）。
pub fn apply_palette_override(base: &mut ZhuyeTheme, palette: &ThemePaletteFile) {
    base.is_dark = palette.appearance == ThemeAppearance::Dark;
    for (slot, raw_hex) in &palette.colors {
        let Some(c) = parse_hex_color(raw_hex) else {
            continue;
        };
        match slot.as_str() {
            "bg" => base.bg = c,
            "bg_2" | "bg2" => base.bg_2 = c,
            "surface" => base.surface = c,
            "surface_2" | "surface2" => base.surface_2 = c,
            "line" | "border" => base.line = c,
            "line_2" | "line2" => base.line_2 = c,
            "line_3" | "line3" => base.line_3 = c,
            "fg" | "foreground" => base.fg = c,
            "fg_2" | "fg2" => base.fg_2 = c,
            "fg_3" | "fg3" | "muted" => base.fg_3 = c,
            "fg_4" | "fg4" => base.fg_4 = c,
            "fill" => base.fill = c,
            "fill_2" | "fill2" => base.fill_2 = c,
            "accent" | "primary" => base.accent = c,
            "accent_hover" => base.accent_hover = c,
            "accent_active" => base.accent_active = c,
            "accent_soft" => base.accent_soft = c,
            "accent_bg" => base.accent_bg = c,
            "accent_line" => base.accent_line = c,
            "ok" | "success" => base.ok = c,
            "warn" | "warning" => base.warn = c,
            "danger" | "error" => base.danger = c,
            "diff_add_fg" => base.diff_add_fg = c,
            "diff_del_fg" => base.diff_del_fg = c,
            _ => {}
        }
    }
}

/// 在已注册插件主题列表中查找指定 `full_id`。
pub fn find_theme_pack<'a>(
    packs: &'a [LoadedThemePack],
    full_id: &str,
) -> Option<&'a LoadedThemePack> {
    packs.iter().find(|p| p.full_id == full_id)
}

#[cfg(test)]
mod tests {
    use super::parse_hex_color;

    #[test]
    fn parse_hex_color_rejects_non_ascii_without_panic() {
        // `#中` 与 `#中中` 的字节长度恰好为 3 与 6，曾导致 UTF-8 切片边界 panic。
        assert!(parse_hex_color("#中").is_none());
        assert!(parse_hex_color("#中中").is_none());
        assert!(parse_hex_color("#a中").is_none());
        assert!(parse_hex_color("#abc").is_some());
        assert!(parse_hex_color("#112233").is_some());
        assert!(parse_hex_color("#11223344").is_some());
    }
}
