//! 将共享 IPC [`BrowserInputPayload`] 无损映射至 CEF `BrowserHost` 原生输入与 IME 接口。

use cef::{CefString, ImplBrowserHost, KeyEvent, KeyEventType, MouseButtonType, MouseEvent, Range};
use serde_json::json;
use zhuye_browser_ipc::BrowserInputPayload;

use super::render_handler::TabRenderShared;

fn coord_to_i32(norm: f64, dim: f64) -> Option<i32> {
    if !norm.is_finite() || !dim.is_finite() {
        return None;
    }
    let v = (norm * dim).round();
    if !v.is_finite() {
        return None;
    }
    Some(v.clamp(i32::MIN as f64, i32::MAX as f64) as i32)
}

/// 在 `TID_UI` 上向目标 `BrowserHost` 投递一条原生输入或 IME 事件。
pub fn dispatch_input_to_cef(
    host: &cef::BrowserHost,
    payload: &BrowserInputPayload,
    render: &TabRenderShared,
) {
    let (width, height, _) = render.metrics();
    let w = width.max(1) as f64;
    let h = height.max(1) as f64;

    match payload {
        BrowserInputPayload::MouseMove { x, y, modifiers } => {
            let (Some(ix), Some(iy)) = (coord_to_i32(*x, w), coord_to_i32(*y, h)) else {
                return;
            };
            let ev = MouseEvent {
                x: ix,
                y: iy,
                modifiers: cdp_mods_to_cef(*modifiers),
            };
            host.send_mouse_move_event(Some(&ev), 0);
        }
        BrowserInputPayload::MouseDown {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => {
            let (Some(ix), Some(iy)) = (coord_to_i32(*x, w), coord_to_i32(*y, h)) else {
                return;
            };
            let ev = MouseEvent {
                x: ix,
                y: iy,
                modifiers: cdp_mods_to_cef(*modifiers),
            };
            host.send_mouse_click_event(
                Some(&ev),
                to_cef_button(button),
                0,
                (*click_count).clamp(1, i32::MAX as u32) as i32,
            );
        }
        BrowserInputPayload::MouseUp {
            x,
            y,
            button,
            click_count,
            modifiers,
        } => {
            let (Some(ix), Some(iy)) = (coord_to_i32(*x, w), coord_to_i32(*y, h)) else {
                return;
            };
            let ev = MouseEvent {
                x: ix,
                y: iy,
                modifiers: cdp_mods_to_cef(*modifiers),
            };
            host.send_mouse_click_event(
                Some(&ev),
                to_cef_button(button),
                1,
                (*click_count).clamp(1, i32::MAX as u32) as i32,
            );
        }
        BrowserInputPayload::MouseWheel {
            x,
            y,
            delta_x,
            delta_y,
            modifiers,
        } => {
            if !delta_x.is_finite() || !delta_y.is_finite() {
                return;
            }
            let (Some(mx), Some(my)) = (coord_to_i32(*x, w), coord_to_i32(*y, h)) else {
                return;
            };
            let (ix, iy) = render.accumulate_wheel_delta(*delta_x, *delta_y);
            if ix != 0 || iy != 0 {
                let ev = MouseEvent {
                    x: mx,
                    y: my,
                    modifiers: cdp_mods_to_cef(*modifiers),
                };
                host.send_mouse_wheel_event(Some(&ev), ix, iy);
            }
        }
        BrowserInputPayload::Key {
            action,
            key,
            text,
            virtual_key_code,
            modifiers,
            ..
        } => {
            let cef_mods = cdp_mods_to_cef(*modifiers);
            let vkey = virtual_key_code.unwrap_or(0) as i32;
            let is_up = action == "up";
            let ch_u16 = text
                .as_deref()
                .and_then(|t| t.encode_utf16().next())
                .or_else(|| {
                    (key.chars().count() == 1)
                        .then(|| key.encode_utf16().next())
                        .flatten()
                })
                .unwrap_or(0);

            let key_ev = KeyEvent {
                type_: if is_up {
                    KeyEventType::KEYUP
                } else {
                    KeyEventType::RAWKEYDOWN
                },
                modifiers: cef_mods,
                windows_key_code: vkey,
                native_key_code: vkey,
                is_system_key: 0,
                character: ch_u16,
                unmodified_character: ch_u16,
                focus_on_editable_field: 1,
                ..Default::default()
            };
            host.send_key_event(Some(&key_ev));

            if !is_up
                && (*modifiers & 6) == 0
                && let Some(t) = text.as_deref()
                && !t.is_empty()
            {
                for unit in t.encode_utf16() {
                    let char_ev = KeyEvent {
                        type_: KeyEventType::CHAR,
                        modifiers: cef_mods,
                        windows_key_code: unit as i32,
                        native_key_code: unit as i32,
                        character: unit,
                        unmodified_character: unit,
                        focus_on_editable_field: 1,
                        ..Default::default()
                    };
                    host.send_key_event(Some(&char_ev));
                }
            }
        }
        BrowserInputPayload::InsertText { text } => {
            let cef_txt = CefString::from(text.as_str());
            host.ime_commit_text(Some(&cef_txt), None, 0);
        }
        BrowserInputPayload::ImeSetComposition { text, cursor } => {
            let cef_txt = CefString::from(text.as_str());
            let pos = (*cursor).min(text.encode_utf16().count()) as u32;
            let sel = Range { from: pos, to: pos };
            host.ime_set_composition(Some(&cef_txt), None, None, Some(&sel));
        }
        BrowserInputPayload::ImeCancel => {
            host.ime_cancel_composition();
        }
        BrowserInputPayload::Pinch { x, y, scale } => {
            if !x.is_finite() || !y.is_finite() || !scale.is_finite() || *scale <= 0.0 {
                return;
            }
            let pkt = json!({
                "id": 9_000_001u64,
                "method": "Input.synthesizePinchGesture",
                "params": {
                    "x": x * w,
                    "y": y * h,
                    "scaleFactor": scale
                }
            });
            host.send_dev_tools_message(Some(pkt.to_string().as_bytes()));
        }
    }
}

fn to_cef_button(button: &str) -> MouseButtonType {
    match button {
        "right" => MouseButtonType::RIGHT,
        "middle" => MouseButtonType::MIDDLE,
        _ => MouseButtonType::LEFT,
    }
}

/// 将 CDP 位掩码（Alt=1 / Ctrl=2 / Meta=4 / Shift=8）转换为 CEF `cef_event_flags_t`。
fn cdp_mods_to_cef(cdp: u32) -> u32 {
    let mut flags = 0u32;
    if (cdp & 1) != 0 {
        flags |= 1 << 4; // EVENTFLAG_ALT_DOWN
    }
    if (cdp & 2) != 0 {
        flags |= 1 << 2; // EVENTFLAG_CONTROL_DOWN
    }
    if (cdp & 4) != 0 {
        flags |= 1 << 7; // EVENTFLAG_COMMAND_DOWN
    }
    if (cdp & 8) != 0 {
        flags |= 1 << 1; // EVENTFLAG_SHIFT_DOWN
    }
    flags
}
