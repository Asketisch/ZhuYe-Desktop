//! 受控浏览器键盘虚拟键码与标准 DOM `KeyboardEvent.code` 映射。

/// 特殊键的 Windows 虚拟键码（CDP `windowsVirtualKeyCode` / CEF `windows_key_code`）。
///
/// 小写字母统一折算到 `65..=90`，标点使用标准 OEM 键码（如 `.` -> `190`，`-` -> `189`），
/// 避免直接拿 ASCII 码位与 `VK_DELETE(46)` / `VK_NUMPAD1..F11(97..122)` 发生键位碰撞。
pub fn virtual_key_code(key: &str) -> u32 {
    match key {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Shift" => 16,
        "Control" => 17,
        "Alt" => 18,
        "Pause" => 19,
        "CapsLock" => 20,
        "Escape" => 27,
        " " => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "Meta" => 91,
        "ContextMenu" => 93,
        "F1" => 112,
        "F2" => 113,
        "F3" => 114,
        "F4" => 115,
        "F5" => 116,
        "F6" => 117,
        "F7" => 118,
        "F8" => 119,
        "F9" => 120,
        "F10" => 121,
        "F11" => 122,
        "F12" => 123,
        _ => {
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return 0;
            };
            match c {
                'a'..='z' => c.to_ascii_uppercase() as u32,
                'A'..='Z' | '0'..='9' => c as u32,
                '!' => 49,
                '@' => 50,
                '#' => 51,
                '$' => 52,
                '%' => 53,
                '^' => 54,
                '&' => 55,
                '*' => 56,
                '(' => 57,
                ')' => 48,
                ';' | ':' => 186,
                '=' | '+' => 187,
                ',' | '<' => 188,
                '-' | '_' => 189,
                '.' | '>' => 190,
                '/' | '?' => 191,
                '`' | '~' => 192,
                '[' | '{' => 219,
                '\\' | '|' => 220,
                ']' | '}' => 221,
                '\'' | '"' => 222,
                _ => 0,
            }
        }
    }
}

/// 将 GPUI 按键名与 Web `key` 映射为标准 DOM `KeyboardEvent.code` 物理键码。
pub fn web_keyboard_code(gpui_key: &str, web_key: &str) -> String {
    match gpui_key {
        "enter" => "Enter".into(),
        "backspace" => "Backspace".into(),
        "tab" => "Tab".into(),
        "escape" => "Escape".into(),
        "space" => "Space".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "delete" => "Delete".into(),
        "insert" => "Insert".into(),
        "-" | "_" => "Minus".into(),
        "=" | "+" => "Equal".into(),
        "[" | "{" => "BracketLeft".into(),
        "]" | "}" => "BracketRight".into(),
        "\\" | "|" => "Backslash".into(),
        ";" | ":" => "Semicolon".into(),
        "'" | "\"" => "Quote".into(),
        "`" | "~" => "Backquote".into(),
        "," | "<" => "Comma".into(),
        "." | ">" => "Period".into(),
        "/" | "?" => "Slash".into(),
        other if other.starts_with('f') && other[1..].parse::<u8>().is_ok() => other.to_uppercase(),
        other => {
            let mut chars = other.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if c.is_ascii_alphabetic() {
                    return format!("Key{}", c.to_ascii_uppercase());
                }
                if c.is_ascii_digit() {
                    return format!("Digit{c}");
                }
            }
            if web_key.len() == 1
                && let Some(c) = web_key.chars().next()
                && c.is_ascii_alphabetic()
            {
                return format!("Key{}", c.to_ascii_uppercase());
            }
            other.to_string()
        }
    }
}
