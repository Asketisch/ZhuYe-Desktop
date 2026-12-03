//! 终端配色解析、VT 键盘序列编码与 SGR 鼠标协议编码。

use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Rgb};
use gpui_kit::{Hsla, KeyDownEvent, MouseButton};

use crate::theme::{ZhuyeTheme, rgba_u8};

/// 将 xterm-256 调色盘索引（`16..=255`）与 `NamedColor` 映射为 GPUI `Hsla`。
pub fn resolve_ansi_color(
    color: AnsiColor,
    palette: &Colors,
    theme: &ZhuyeTheme,
    flags: Flags,
) -> Hsla {
    let resolved = match color {
        AnsiColor::Spec(rgb) => rgb_to_hsla(rgb),
        AnsiColor::Indexed(idx) => {
            if let Some(rgb) = palette[idx as usize] {
                rgb_to_hsla(rgb)
            } else {
                indexed_256_color(idx, theme)
            }
        }
        AnsiColor::Named(named) => {
            if let Some(rgb) = palette[named] {
                rgb_to_hsla(rgb)
            } else {
                named_color_hsla(named, theme)
            }
        }
    };

    if flags.contains(Flags::DIM) {
        let mut c = resolved;
        c.a *= 0.66;
        c
    } else {
        resolved
    }
}

fn rgb_to_hsla(rgb: Rgb) -> Hsla {
    rgba_u8(rgb.r, rgb.g, rgb.b, 1.0)
}

fn named_color_hsla(named: NamedColor, theme: &ZhuyeTheme) -> Hsla {
    match named {
        NamedColor::Foreground => theme.term_fg,
        NamedColor::Background => theme.term_bg,
        NamedColor::Cursor => theme.fg,
        NamedColor::BrightForeground => theme.fg,
        NamedColor::DimForeground => theme.fg_3,
        NamedColor::Black => {
            if theme.is_dark {
                rgba_u8(36, 36, 35, 1.0)
            } else {
                theme.fg
            }
        }
        NamedColor::Red => theme.danger,
        NamedColor::Green => theme.ok,
        NamedColor::Yellow => theme.accent,
        NamedColor::Blue => {
            if theme.is_dark {
                rgba_u8(122, 162, 214, 1.0)
            } else {
                rgba_u8(54, 98, 160, 1.0)
            }
        }
        NamedColor::Magenta => {
            if theme.is_dark {
                rgba_u8(186, 148, 196, 1.0)
            } else {
                rgba_u8(128, 72, 144, 1.0)
            }
        }
        NamedColor::Cyan => {
            if theme.is_dark {
                rgba_u8(126, 184, 178, 1.0)
            } else {
                rgba_u8(46, 122, 118, 1.0)
            }
        }
        NamedColor::White => theme.term_fg,
        NamedColor::BrightBlack => theme.fg_4,
        NamedColor::BrightRed => theme.warn,
        NamedColor::BrightGreen => theme.diff_add_fg,
        NamedColor::BrightYellow => theme.accent_hover,
        NamedColor::BrightBlue => {
            if theme.is_dark {
                rgba_u8(152, 188, 232, 1.0)
            } else {
                rgba_u8(74, 124, 188, 1.0)
            }
        }
        NamedColor::BrightMagenta => {
            if theme.is_dark {
                rgba_u8(206, 172, 216, 1.0)
            } else {
                rgba_u8(152, 92, 168, 1.0)
            }
        }
        NamedColor::BrightCyan => {
            if theme.is_dark {
                rgba_u8(152, 208, 202, 1.0)
            } else {
                rgba_u8(64, 146, 142, 1.0)
            }
        }
        NamedColor::BrightWhite => theme.fg,
        NamedColor::DimBlack => theme.fg_4,
        NamedColor::DimRed => theme.diff_del_fg,
        NamedColor::DimGreen => theme.ok,
        NamedColor::DimYellow => theme.accent_active,
        NamedColor::DimBlue => rgba_u8(96, 132, 176, 1.0),
        NamedColor::DimMagenta => rgba_u8(148, 118, 158, 1.0),
        NamedColor::DimCyan => rgba_u8(98, 148, 144, 1.0),
        NamedColor::DimWhite => theme.fg_2,
    }
}

fn indexed_256_color(idx: u8, theme: &ZhuyeTheme) -> Hsla {
    match idx {
        0 => named_color_hsla(NamedColor::Black, theme),
        1 => named_color_hsla(NamedColor::Red, theme),
        2 => named_color_hsla(NamedColor::Green, theme),
        3 => named_color_hsla(NamedColor::Yellow, theme),
        4 => named_color_hsla(NamedColor::Blue, theme),
        5 => named_color_hsla(NamedColor::Magenta, theme),
        6 => named_color_hsla(NamedColor::Cyan, theme),
        7 => named_color_hsla(NamedColor::White, theme),
        8 => named_color_hsla(NamedColor::BrightBlack, theme),
        9 => named_color_hsla(NamedColor::BrightRed, theme),
        10 => named_color_hsla(NamedColor::BrightGreen, theme),
        11 => named_color_hsla(NamedColor::BrightYellow, theme),
        12 => named_color_hsla(NamedColor::BrightBlue, theme),
        13 => named_color_hsla(NamedColor::BrightMagenta, theme),
        14 => named_color_hsla(NamedColor::BrightCyan, theme),
        15 => named_color_hsla(NamedColor::BrightWhite, theme),
        16..=231 => {
            let n = idx - 16;
            let b = n % 6;
            let g = (n / 6) % 6;
            let r = n / 36;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            rgba_u8(level(r), level(g), level(b), 1.0)
        }
        232..=255 => {
            let v = 8 + (idx - 232) * 10;
            rgba_u8(v, v, v, 1.0)
        }
    }
}

/// 解析单元前景色与背景色，同时处理 `INVERSE` 反色、默认透明背景与选区高亮。
pub fn resolve_cell_colors(
    fg_raw: AnsiColor,
    bg_raw: AnsiColor,
    flags: Flags,
    palette: &Colors,
    theme: &ZhuyeTheme,
    selected: bool,
) -> (Hsla, Option<Hsla>) {
    let mut fg = resolve_ansi_color(fg_raw, palette, theme, flags);
    let mut bg = match bg_raw {
        AnsiColor::Named(NamedColor::Background) => None,
        other => Some(resolve_ansi_color(other, palette, theme, Flags::empty())),
    };

    if flags.contains(Flags::INVERSE) {
        let orig_bg = bg.unwrap_or(theme.term_bg);
        bg = Some(fg);
        fg = orig_bg;
    }

    if flags.contains(Flags::HIDDEN) {
        fg = bg.unwrap_or(theme.term_bg);
    }

    if selected {
        bg = Some(theme.accent_bg);
    }

    (fg, bg)
}

/// 将 GPUI 按键事件编码为标准 VT / xterm 字节流（返回 `None` 表示由上层快捷键消费）。
pub fn encode_key_event(event: &KeyDownEvent, mode: TermMode) -> Option<Vec<u8>> {
    let ks = &event.keystroke;
    // Cmd 组合键（macOS 平台键）保留给系统与复制粘贴快捷键，不送入 PTY。
    if ks.modifiers.platform {
        return None;
    }

    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let mod_code = csi_modifier_param(ks.modifiers);

    let seq: Option<Vec<u8>> = match ks.key.as_str() {
        "enter" => Some(vec![b'\r']),
        "backspace" => Some(if ks.modifiers.alt {
            vec![0x1b, 0x7f]
        } else {
            vec![0x7f]
        }),
        "tab" => Some(if ks.modifiers.shift {
            b"\x1b[Z".to_vec()
        } else {
            vec![b'\t']
        }),
        "escape" => Some(vec![0x1b]),
        "up" => Some(arrow_seq('A', app_cursor, mod_code)),
        "down" => Some(arrow_seq('B', app_cursor, mod_code)),
        "right" => Some(arrow_seq('C', app_cursor, mod_code)),
        "left" => Some(arrow_seq('D', app_cursor, mod_code)),
        "home" => Some(arrow_seq('H', app_cursor, mod_code)),
        "end" => Some(arrow_seq('F', app_cursor, mod_code)),
        "insert" => Some(tilde_seq(2, mod_code)),
        "delete" => Some(tilde_seq(3, mod_code)),
        "pageup" => Some(tilde_seq(5, mod_code)),
        "pagedown" => Some(tilde_seq(6, mod_code)),
        "f1" => Some(ss3_or_csi('P', mod_code)),
        "f2" => Some(ss3_or_csi('Q', mod_code)),
        "f3" => Some(ss3_or_csi('R', mod_code)),
        "f4" => Some(ss3_or_csi('S', mod_code)),
        "f5" => Some(tilde_seq(15, mod_code)),
        "f6" => Some(tilde_seq(17, mod_code)),
        "f7" => Some(tilde_seq(18, mod_code)),
        "f8" => Some(tilde_seq(19, mod_code)),
        "f9" => Some(tilde_seq(20, mod_code)),
        "f10" => Some(tilde_seq(21, mod_code)),
        "f11" => Some(tilde_seq(23, mod_code)),
        "f12" => Some(tilde_seq(24, mod_code)),
        _ => None,
    };
    if seq.is_some() {
        return seq;
    }

    // Ctrl + 单字节 ASCII 字母或常见符号。
    if ks.modifiers.control {
        if let Some(ctrl_byte) = encode_ctrl_key(&ks.key) {
            return Some(if ks.modifiers.alt {
                vec![0x1b, ctrl_byte]
            } else {
                vec![ctrl_byte]
            });
        }
    }

    // 普通可打印文本 / Unicode（含 Alt 前缀）。
    if let Some(ch) = ks.key_char.as_deref()
        && !ch.is_empty()
    {
        let mut bytes = Vec::with_capacity(ch.len() + 1);
        if ks.modifiers.alt {
            bytes.push(0x1b);
        }
        bytes.extend_from_slice(ch.as_bytes());
        return Some(bytes);
    }

    if ks.key.len() == 1 {
        let mut bytes = Vec::with_capacity(2);
        if ks.modifiers.alt {
            bytes.push(0x1b);
        }
        bytes.extend_from_slice(ks.key.as_bytes());
        return Some(bytes);
    }

    None
}

fn csi_modifier_param(m: gpui_kit::Modifiers) -> u8 {
    let mut mask = 0u8;
    if m.shift {
        mask |= 1;
    }
    if m.alt {
        mask |= 2;
    }
    if m.control {
        mask |= 4;
    }
    if mask == 0 { 0 } else { mask + 1 }
}

fn arrow_seq(suffix: char, app_cursor: bool, mod_code: u8) -> Vec<u8> {
    if mod_code > 0 {
        format!("\x1b[1;{mod_code}{suffix}").into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', suffix as u8]
    } else {
        vec![0x1b, b'[', suffix as u8]
    }
}

fn ss3_or_csi(suffix: char, mod_code: u8) -> Vec<u8> {
    if mod_code > 0 {
        format!("\x1b[1;{mod_code}{suffix}").into_bytes()
    } else {
        vec![0x1b, b'O', suffix as u8]
    }
}

fn tilde_seq(num: u8, mod_code: u8) -> Vec<u8> {
    if mod_code > 0 {
        format!("\x1b[{num};{mod_code}~").into_bytes()
    } else {
        format!("\x1b[{num}~").into_bytes()
    }
}

fn encode_ctrl_key(key: &str) -> Option<u8> {
    if key == "space" || key == " " || key == "@" {
        return Some(0);
    }
    if key.len() != 1 {
        return None;
    }
    let ch = key.as_bytes()[0];
    match ch {
        b'a'..=b'z' => Some(ch - b'a' + 1),
        b'A'..=b'Z' => Some(ch - b'A' + 1),
        b'[' => Some(27),
        b'\\' => Some(28),
        b']' => Some(29),
        b'^' | b'~' => Some(30),
        b'_' | b'/' => Some(31),
        _ => None,
    }
}

/// 将鼠标事件按 xterm SGR 1006 模式编码。
pub fn encode_mouse_sgr(
    button: MouseButton,
    pressed: bool,
    col_1based: usize,
    row_1based: usize,
    modifiers: gpui_kit::Modifiers,
) -> Option<Vec<u8>> {
    let mut cb: u8 = match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::Navigate(_) => return None,
    };
    if modifiers.shift {
        cb |= 4;
    }
    if modifiers.alt {
        cb |= 8;
    }
    if modifiers.control {
        cb |= 16;
    }
    let end = if pressed { 'M' } else { 'm' };
    Some(
        format!(
            "\x1b[<{cb};{};{}{end}",
            col_1based.max(1),
            row_1based.max(1)
        )
        .into_bytes(),
    )
}

/// 将括号粘贴模式包装为安全字节流。
pub fn wrap_paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    if !bracketed {
        return text.as_bytes().to_vec();
    }
    let mut out = Vec::with_capacity(text.len() + 12);
    out.extend_from_slice(b"\x1b[200~");
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(b"\x1b[201~");
    out
}
