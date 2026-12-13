//! 浏览器输入事件单元测试。

use serde_json::json;

use super::*;

#[test]
fn input_events_accept_frontend_camel_case_fields() {
    let mouse: BrowserInputEvent = serde_json::from_value(
        json!({"type":"mouseDown", "x":0.5, "y":0.5, "button":"left", "clickCount":2, "modifiers":0}),
    )
    .unwrap();
    assert!(matches!(
        mouse,
        BrowserInputEvent::MouseDown { click_count: 2, .. }
    ));
    let wheel: BrowserInputEvent = serde_json::from_value(
        json!({"type":"mouseWheel", "x":0.5, "y":0.5, "deltaX":1, "deltaY":-10, "modifiers":0}),
    )
    .unwrap();
    assert!(matches!(
        wheel,
        BrowserInputEvent::MouseWheel {
            delta_x: 1.0,
            delta_y: -10.0,
            ..
        }
    ));
    let key: BrowserInputEvent = serde_json::from_value(
        json!({"type":"key", "action":"down", "key":"a", "code":"KeyA", "virtualKeyCode":65, "modifiers":0}),
    )
    .unwrap();
    assert!(matches!(
        key,
        BrowserInputEvent::Key {
            virtual_key_code: Some(65),
            ..
        }
    ));
}

#[test]
fn sanitize_modifiers_keeps_only_known_bits() {
    assert_eq!(sanitize_modifiers(0), 0);
    assert_eq!(sanitize_modifiers(1 | 2 | 4 | 8), 15);
    assert_eq!(sanitize_modifiers(16), 0);
    assert_eq!(sanitize_modifiers(1 | 64), 1);
}

#[test]
fn map_point_scales_by_viewport() {
    assert_eq!(map_point(0.5, 0.25, (1280.0, 800.0)), (640.0, 200.0));
    assert_eq!(map_point(0.0, 0.0, (1280.0, 800.0)), (0.0, 0.0));
    assert_eq!(map_point(1.0, 1.0, (1280.0, 800.0)), (1280.0, 800.0));
}

#[test]
fn virtual_key_code_covers_special_and_printable_keys() {
    assert_eq!(virtual_key_code("Enter"), 13);
    assert_eq!(virtual_key_code("Tab"), 9);
    assert_eq!(virtual_key_code("Backspace"), 8);
    assert_eq!(virtual_key_code("Delete"), 46);
    assert_eq!(virtual_key_code("Escape"), 27);
    assert_eq!(virtual_key_code("ArrowLeft"), 37);
    assert_eq!(virtual_key_code("ArrowDown"), 40);
    assert_eq!(virtual_key_code("a"), 65);
    assert_eq!(virtual_key_code("Z"), 90);
    assert_eq!(virtual_key_code("."), 190);
    assert_eq!(virtual_key_code("-"), 189);
    assert_eq!(virtual_key_code("/"), 191);
    assert_eq!(virtual_key_code("!"), 49);
    assert_eq!(virtual_key_code("Shift"), 16);
    assert_eq!(web_keyboard_code("a", "a"), "KeyA");
    assert_eq!(web_keyboard_code("5", "5"), "Digit5");
    assert_eq!(web_keyboard_code(".", "."), "Period");
    assert_eq!(web_keyboard_code("enter", "Enter"), "Enter");
}

#[test]
fn key_down_carries_text_but_key_up_does_not() {
    let down = key_event_params("down", "a", "KeyA", Some("a"), 65, 0);
    assert_eq!(down["type"], "keyDown");
    assert_eq!(down["text"], "a");
    assert_eq!(down["windowsVirtualKeyCode"], 65);

    let up = key_event_params("up", "a", "KeyA", Some("a"), 65, 0);
    assert_eq!(up["type"], "keyUp");
    assert!(up.get("text").is_none());
}

#[test]
fn key_event_without_text_omits_text_field() {
    let params = key_event_params("down", "Enter", "Enter", None, 13, 0);
    assert!(params.get("text").is_none());
    assert_eq!(params["type"], "keyDown");
}

#[test]
fn ime_and_insert_text_translate_to_cdp_and_ipc() {
    let ins = BrowserInputEvent::InsertText {
        text: "你好世界".into(),
    };
    let (method, params) = to_cdp_command(&ins, (1280.0, 800.0));
    assert_eq!(method, "Input.insertText");
    assert_eq!(params["text"], "你好世界");
    assert!(matches!(
        to_ipc_payload(&ins),
        BrowserInputPayload::InsertText { .. }
    ));

    let ime = BrowserInputEvent::ImeSetComposition {
        text: "nihao".into(),
        cursor: 5,
    };
    let (m2, p2) = to_cdp_command(&ime, (1280.0, 800.0));
    assert_eq!(m2, "Input.imeSetComposition");
    assert_eq!(p2["text"], "nihao");
    assert_eq!(p2["selectionStart"], 5);
}
