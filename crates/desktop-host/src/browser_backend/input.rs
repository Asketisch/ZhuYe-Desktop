//! 面板输入注入：把桌面面板的鼠标 / 滚轮 / 键盘事件转成 CDP Input 域命令。
//!
//! 与帧流**共用同一条页面级连接**（见 `super::run_page_session`）：
//! screencast 连的是 page target 的 `webSocketDebuggerUrl`，Input 域命令
//! 同属 page 域，直接在同一条连接上发即可 —— 无需每次输入都新建
//! websocket（那会让拖动手感崩掉）。
//!
//! ## 坐标约定
//!
//! 前端送**归一化坐标**（0..1，相对面板里渲染出来的画面），后端乘以
//! 页面 CSS 视口尺寸换算成页面坐标：
//!
//! ```text
//! page_x = nx * viewport_width
//! page_y = ny * viewport_height
//! ```
//!
//! 归一化成立的前提：screencast 帧是视口的**等比缩放**
//! （`maxWidth`/`maxHeight` 约束），帧宽高比与视口一致 —— 故归一化
//! 与缩放因子无关。视口尺寸由 `Page.getLayoutMetrics` 的
//! `cssVisualViewport` 取得（CSS 像素）。
//!
//! ## 修饰键
//!
//! CDP 的 `modifiers` 是位掩码：Alt=1 / Ctrl=2 / Meta=4 / Shift=8。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserInputPayload;

/// 桌面面板的一次输入事件（前端 → 后端）。
///
/// `x` / `y` 是**归一化坐标**（0..1，相对面板画面）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BrowserInputEvent {
    /// 鼠标移动（hover）。
    MouseMove { x: f64, y: f64, modifiers: u32 },
    /// 鼠标按下。
    MouseDown {
        x: f64,
        y: f64,
        button: String,
        #[serde(alias = "click_count")]
        click_count: u32,
        modifiers: u32,
    },
    /// 鼠标抬起。
    MouseUp {
        x: f64,
        y: f64,
        button: String,
        #[serde(alias = "click_count")]
        click_count: u32,
        modifiers: u32,
    },
    /// 滚轮。
    MouseWheel {
        x: f64,
        y: f64,
        #[serde(alias = "delta_x")]
        delta_x: f64,
        #[serde(alias = "delta_y")]
        delta_y: f64,
        modifiers: u32,
    },
    /// 键盘（`action` = `down` / `up`）。
    Key {
        action: String,
        key: String,
        code: String,
        #[serde(default)]
        text: Option<String>,
        /// 前端可给出虚拟键码；缺省时后端按 `key` 推导。
        #[serde(default)]
        #[serde(alias = "virtual_key_code")]
        virtual_key_code: Option<u32>,
        modifiers: u32,
    },
    /// 直接插入完整文本（非 ASCII / IME 上屏文本）。
    InsertText { text: String },
    /// IME 输入法组合态预览串。
    ImeSetComposition { text: String, cursor: usize },
    /// 取消当前 IME 组合态。
    ImeCancel,
    /// 双指捏合缩放手势。
    Pinch { x: f64, y: f64, scale: f64 },
}

/// Alt=1 / Ctrl=2 / Meta=4 / Shift=8 的位掩码。
pub const MODIFIER_ALT: u32 = 1;
pub const MODIFIER_CTRL: u32 = 2;
pub const MODIFIER_META: u32 = 4;
pub const MODIFIER_SHIFT: u32 = 8;

/// 已知修饰键位的全集。
pub const MODIFIER_MASK: u32 = MODIFIER_ALT | MODIFIER_CTRL | MODIFIER_META | MODIFIER_SHIFT;

/// 只保留已知位(前端若传了别的位,丢弃 —— CDP 不认自定义位)。
pub fn sanitize_modifiers(modifiers: u32) -> u32 {
    modifiers & MODIFIER_MASK
}

/// 归一化坐标 → 页面 CSS 像素坐标。
pub fn map_point(nx: f64, ny: f64, viewport: (f64, f64)) -> (f64, f64) {
    (nx * viewport.0, ny * viewport.1)
}

/// 特殊键的 Windows 虚拟键码（CDP 的 `windowsVirtualKeyCode`）。
///
/// 可打印 ASCII 用其码位；其余按 WebKit/Chromium 的常规映射。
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
            // 单字符可打印键：取其码位（Unicode 码点即 ASCII 时等价）。
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if !c.is_control() => c as u32,
                _ => 0,
            }
        }
    }
}

/// 键盘事件的 CDP 参数（`Input.dispatchKeyEvent`）。
///
/// `keyDown` 携带 `text`（可打印字符才有），`keyUp` 不带 —— 与
/// Chromium 自身的键盘事件序列一致。
pub fn key_event_params(
    action: &str,
    key: &str,
    code: &str,
    text: Option<&str>,
    vkey: u32,
    modifiers: u32,
) -> Value {
    let mut params = json!({
        "type": if action == "up" { "keyUp" } else { "keyDown" },
        "key": key,
        "code": code,
        "windowsVirtualKeyCode": vkey,
        "modifiers": modifiers,
    });
    if action != "up" {
        if let Some(t) = text {
            if !t.is_empty() {
                params["text"] = json!(t);
            }
        }
    }
    params
}

/// 鼠标事件的 CDP 参数（`Input.dispatchMouseEvent`）。
pub fn mouse_event_params(
    event_type: &str,
    x: f64,
    y: f64,
    button: &str,
    click_count: u32,
    modifiers: u32,
) -> Value {
    json!({
        "type": event_type,
        "x": x,
        "y": y,
        "button": button,
        "clickCount": click_count,
        "modifiers": modifiers,
    })
}

/// 把一次输入事件翻译成页面域 CDP 命令（方法 + 参数）。
///
/// 坐标在此处由归一化换算成页面像素 —— 调用方需给出页面 CSS 视口尺寸。
pub fn to_cdp_command(event: &BrowserInputEvent, viewport: (f64, f64)) -> (String, Value) {
    match event {
        BrowserInputEvent::MouseMove { x, y, modifiers } => {
            let (px, py) = map_point(*x, *y, viewport);
            (
                "Input.dispatchMouseEvent".to_string(),
                mouse_event_params(
                    "mouseMoved",
                    px,
                    py,
                    "none",
                    0,
                    sanitize_modifiers(*modifiers),
                ),
            )
        }
        BrowserInputEvent::MouseDown {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => {
            let (px, py) = map_point(*x, *y, viewport);
            (
                "Input.dispatchMouseEvent".to_string(),
                mouse_event_params(
                    "mousePressed",
                    px,
                    py,
                    button,
                    *click_count,
                    sanitize_modifiers(*modifiers),
                ),
            )
        }
        BrowserInputEvent::MouseUp {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => {
            let (px, py) = map_point(*x, *y, viewport);
            (
                "Input.dispatchMouseEvent".to_string(),
                mouse_event_params(
                    "mouseReleased",
                    px,
                    py,
                    button,
                    *click_count,
                    sanitize_modifiers(*modifiers),
                ),
            )
        }
        BrowserInputEvent::MouseWheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        } => {
            let (px, py) = map_point(*x, *y, viewport);
            let mut params = mouse_event_params(
                "mouseWheel",
                px,
                py,
                "none",
                0,
                sanitize_modifiers(*modifiers),
            );
            params["deltaX"] = json!(delta_x);
            params["deltaY"] = json!(delta_y);
            ("Input.dispatchMouseEvent".to_string(), params)
        }
        BrowserInputEvent::Key {
            action,
            key,
            code,
            text,
            virtual_key_code,
            modifiers,
        } => {
            let vkey = virtual_key_code.unwrap_or_else(|| virtual_key_code_for(key));
            (
                "Input.dispatchKeyEvent".to_string(),
                key_event_params(
                    action,
                    key,
                    code,
                    text.as_deref(),
                    vkey,
                    sanitize_modifiers(*modifiers),
                ),
            )
        }
        BrowserInputEvent::InsertText { text } => {
            ("Input.insertText".to_string(), json!({ "text": text }))
        }
        BrowserInputEvent::ImeSetComposition { text, cursor } => (
            "Input.imeSetComposition".to_string(),
            json!({
                "text": text,
                "selectionStart": cursor,
                "selectionEnd": cursor,
            }),
        ),
        BrowserInputEvent::ImeCancel => (
            "Input.imeSetComposition".to_string(),
            json!({
                "text": "",
                "selectionStart": 0,
                "selectionEnd": 0,
            }),
        ),
        BrowserInputEvent::Pinch { x, y, scale } => {
            let (px, py) = map_point(*x, *y, viewport);
            (
                "Input.synthesizePinchGesture".to_string(),
                json!({
                    "x": px,
                    "y": py,
                    "scaleFactor": scale,
                }),
            )
        }
    }
}

/// 将宿主输入事件转换为共享 IPC 传输载荷（供 CEF Sidecar 直投）。
pub fn to_ipc_payload(event: &BrowserInputEvent) -> BrowserInputPayload {
    match event {
        BrowserInputEvent::MouseMove { x, y, modifiers } => BrowserInputPayload::MouseMove {
            x: *x,
            y: *y,
            modifiers: sanitize_modifiers(*modifiers),
        },
        BrowserInputEvent::MouseDown {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => BrowserInputPayload::MouseDown {
            x: *x,
            y: *y,
            button: button.clone(),
            click_count: *click_count,
            modifiers: sanitize_modifiers(*modifiers),
        },
        BrowserInputEvent::MouseUp {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => BrowserInputPayload::MouseUp {
            x: *x,
            y: *y,
            button: button.clone(),
            click_count: *click_count,
            modifiers: sanitize_modifiers(*modifiers),
        },
        BrowserInputEvent::MouseWheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        } => BrowserInputPayload::MouseWheel {
            x: *x,
            y: *y,
            delta_x: *delta_x,
            delta_y: *delta_y,
            modifiers: sanitize_modifiers(*modifiers),
        },
        BrowserInputEvent::Key {
            action,
            key,
            code,
            text,
            virtual_key_code,
            modifiers,
        } => BrowserInputPayload::Key {
            action: action.clone(),
            key: key.clone(),
            code: code.clone(),
            text: text.clone(),
            virtual_key_code: Some(virtual_key_code.unwrap_or_else(|| virtual_key_code_for(key))),
            modifiers: sanitize_modifiers(*modifiers),
        },
        BrowserInputEvent::InsertText { text } => {
            BrowserInputPayload::InsertText { text: text.clone() }
        }
        BrowserInputEvent::ImeSetComposition { text, cursor } => {
            BrowserInputPayload::ImeSetComposition {
                text: text.clone(),
                cursor: *cursor,
            }
        }
        BrowserInputEvent::ImeCancel => BrowserInputPayload::ImeCancel,
        BrowserInputEvent::Pinch { x, y, scale } => BrowserInputPayload::Pinch {
            x: *x,
            y: *y,
            scale: *scale,
        },
    }
}

/// 事件里给定的虚拟键码优先，缺省按 `key` 推导。
fn virtual_key_code_for(key: &str) -> u32 {
    virtual_key_code(key)
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
