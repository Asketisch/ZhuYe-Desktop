//! 受控浏览器画布输入归一与双击状态机（1:1 映射 `src/logic/workbench/browser/browserInput.ts`）。

use std::ops::Range;

use gpui_kit::{Bounds, KeyDownEvent, KeyUpEvent, Modifiers, MouseButton, Pixels, Point};
use zhuye_desktop_host::services::browser::{
    BrowserInputEvent, virtual_key_code, web_keyboard_code,
};

/// 连击时间窗（毫秒，对齐 DOUBLE_CLICK_MS）。
const DOUBLE_CLICK_MS: u64 = 500;
/// 连击归一化坐标容差（对齐 DOUBLE_CLICK_SLOP）。
const DOUBLE_CLICK_SLOP: f64 = 0.01;

/// 矩形几何区域（逻辑像素）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl FrameRect {
    /// 基于容器矩形与目标帧宽高比计算 `ObjectFit::Contain` 的实际显示矩形。
    pub fn aspect_contain(bounds: Bounds<Pixels>, img_w: u32, img_h: u32) -> Self {
        let bw = f64::from(bounds.size.width.as_f32()).max(0.0);
        let bh = f64::from(bounds.size.height.as_f32()).max(0.0);
        let bl = f64::from(bounds.origin.x.as_f32());
        let bt = f64::from(bounds.origin.y.as_f32());
        if bw <= 0.0 || bh <= 0.0 || img_w == 0 || img_h == 0 {
            return Self {
                left: bl,
                top: bt,
                width: bw,
                height: bh,
            };
        }
        let scale = (bw / f64::from(img_w)).min(bh / f64::from(img_h));
        let dw = f64::from(img_w) * scale;
        let dh = f64::from(img_h) * scale;
        Self {
            left: bl + (bw - dw) * 0.5,
            top: bt + (bh - dh) * 0.5,
            width: dw,
            height: dh,
        }
    }
}

/// 钳制至 `[0.0, 1.0]`，非有限值兜底为 `0.0`。
pub fn clamp01(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

/// 将屏幕/窗口局部坐标转换为相对画面元素矩形的归一化坐标 `(0..1, 0..1)`。
pub fn normalized_point(client_x: f64, client_y: f64, rect: FrameRect) -> (f64, f64) {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return (0.0, 0.0);
    }
    (
        clamp01((client_x - rect.left) / rect.width),
        clamp01((client_y - rect.top) / rect.height),
    )
}

/// 提取窗口鼠标坐标对应的归一化坐标。
pub fn normalized_gpui_point(pos: Point<Pixels>, rect: FrameRect) -> (f64, f64) {
    normalized_point(f64::from(pos.x.as_f32()), f64::from(pos.y.as_f32()), rect)
}

/// 单字符可打印按键才返回 `text`（控制字符 `< 0x20` 返回 `None`）。
pub fn printable_text(key: &str) -> Option<String> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if (ch as u32) < 0x20 {
        return None;
    }
    Some(key.to_string())
}

/// 双击/三击追踪状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClickState {
    pub count: u32,
    pub time_ms: u64,
    pub x: f64,
    pub y: f64,
}

/// 推进连击计数（500ms + 0.01 容差，上限 3 击）。
pub fn track_click(prev: Option<ClickState>, now_ms: u64, x: f64, y: f64) -> (u32, ClickState) {
    let near = prev.is_some_and(|p| {
        now_ms.saturating_sub(p.time_ms) < DOUBLE_CLICK_MS
            && (p.x - x).abs() < DOUBLE_CLICK_SLOP
            && (p.y - y).abs() < DOUBLE_CLICK_SLOP
    });
    let count = match prev {
        Some(p) if near => (p.count + 1).min(3),
        _ => 1,
    };
    (
        count,
        ClickState {
            count,
            time_ms: now_ms,
            x,
            y,
        },
    )
}

/// 将 GPUI `Modifiers` 编码为 CDP 位掩码（`Alt=1, Ctrl=2, Meta=4, Shift=8`）。
pub fn encode_cdp_modifiers(modifiers: Modifiers) -> u32 {
    let mut mask = 0u32;
    if modifiers.alt {
        mask |= 1;
    }
    if modifiers.control {
        mask |= 2;
    }
    if modifiers.platform {
        mask |= 4;
    }
    if modifiers.shift {
        mask |= 8;
    }
    mask
}

/// 将 GPUI `MouseButton` 转为 CDP 鼠标键名称。
pub fn cdp_button_name(button: MouseButton) -> String {
    match button {
        MouseButton::Left => "left",
        MouseButton::Middle => "middle",
        MouseButton::Right => "right",
        MouseButton::Navigate(_) => "none",
    }
    .to_string()
}

/// 将 GPUI `key` 字符串归一化为 Web `KeyboardEvent.key` 命名（供 CDP vkey 查找）。
pub fn normalize_web_key(gpui_key: &str, key_char: Option<&str>) -> String {
    if let Some(ch) = key_char
        && !ch.is_empty()
        && !ch.chars().all(char::is_control)
    {
        return ch.to_string();
    }
    match gpui_key {
        "enter" => "Enter".to_string(),
        "backspace" => "Backspace".to_string(),
        "tab" => "Tab".to_string(),
        "escape" => "Escape".to_string(),
        "space" => " ".to_string(),
        "left" => "ArrowLeft".to_string(),
        "right" => "ArrowRight".to_string(),
        "up" => "ArrowUp".to_string(),
        "down" => "ArrowDown".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "pageup" => "PageUp".to_string(),
        "pagedown" => "PageDown".to_string(),
        "delete" => "Delete".to_string(),
        "insert" => "Insert".to_string(),
        other if other.starts_with('f') && other[1..].parse::<u8>().is_ok() => other.to_uppercase(),
        other => other.to_string(),
    }
}

/// 从 GPUI 按下事件构造 `BrowserInputEvent::Key`。
pub fn key_down_to_cdp(event: &KeyDownEvent) -> BrowserInputEvent {
    let web_key = normalize_web_key(&event.keystroke.key, event.keystroke.key_char.as_deref());
    let text = printable_text(&web_key);
    let vkey = virtual_key_code(&web_key);
    let code = web_keyboard_code(&event.keystroke.key, &web_key);
    BrowserInputEvent::Key {
        action: "down".to_string(),
        code,
        key: web_key,
        text,
        virtual_key_code: Some(vkey),
        modifiers: encode_cdp_modifiers(event.keystroke.modifiers),
    }
}

/// 从 GPUI 抬起事件构造 `BrowserInputEvent::Key`。
pub fn key_up_to_cdp(event: &KeyUpEvent) -> BrowserInputEvent {
    let web_key = normalize_web_key(&event.keystroke.key, event.keystroke.key_char.as_deref());
    let vkey = virtual_key_code(&web_key);
    let code = web_keyboard_code(&event.keystroke.key, &web_key);
    BrowserInputEvent::Key {
        action: "up".to_string(),
        code,
        key: web_key,
        text: None,
        virtual_key_code: Some(vkey),
        modifiers: encode_cdp_modifiers(event.keystroke.modifiers),
    }
}

/// 浏览器画布的本地 IME 组合态缓冲（跟踪系统输入法 Preedit 选区与锚点位置）。
#[derive(Debug, Clone, Default)]
pub struct ImeBridgeState {
    pub marked_text: String,
    pub selected_utf16: Range<usize>,
    pub last_cursor_norm: (f64, f64),
}

impl ImeBridgeState {
    pub fn marked_range_utf16(&self) -> Option<Range<usize>> {
        let len: usize = self.marked_text.encode_utf16().count();
        (len > 0).then_some(0..len)
    }

    pub fn set_marked(&mut self, text: &str, selected: Option<Range<usize>>) {
        self.marked_text = text.to_string();
        let len = self.marked_text.encode_utf16().count();
        self.selected_utf16 = selected
            .map(|r| r.start.min(len)..r.end.min(len))
            .unwrap_or(len..len);
    }

    pub fn clear(&mut self) {
        self.marked_text.clear();
        self.selected_utf16 = 0..0;
    }
}

/// 浏览器顶层快捷键识别（Mac `Cmd+[` / `]` / `R`，Linux/Win `Alt`/`Ctrl`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserShortcut {
    Back,
    Forward,
    Reload,
    NewTab,
}

/// 根据 GPUI 按键判断是否为浏览器外壳快捷键（触发后不额外当作普通网页按键吞掉或误输入）。
pub fn match_browser_shortcut(event: &KeyDownEvent) -> Option<BrowserShortcut> {
    let mods = event.keystroke.modifiers;
    let primary = if cfg!(target_os = "macos") {
        mods.platform
    } else {
        mods.control
    };
    if !primary || mods.shift {
        if mods.alt && !mods.control && !mods.platform {
            return match event.keystroke.key.as_str() {
                "left" => Some(BrowserShortcut::Back),
                "right" => Some(BrowserShortcut::Forward),
                _ => None,
            };
        }
        return None;
    }
    match event.keystroke.key.as_str() {
        "[" => Some(BrowserShortcut::Back),
        "]" => Some(BrowserShortcut::Forward),
        "r" => Some(BrowserShortcut::Reload),
        "t" => Some(BrowserShortcut::NewTab),
        _ => None,
    }
}
