//! Rust WASM 桌面端插件样板（使用 `wit-bindgen` 绑定 `zhuye:desktop@0.1.0`）。
//!
//! 构建：`cargo component build --release` 或 `cargo build --target wasm32-wasip2 --release`，
//! 将生成的 `.wasm` 重命名为 `./plugin.wasm` 并与 `desktop.toml` / `plugin.toml` 一起打包。

wit_bindgen::generate!({
    path: "../../../crates/desktop-host/src/desktop_plugins/wit",
    world: "zhuye:desktop/desktop-plugin@0.1.0",
});

struct QuickNotes;

impl exports::zhuye::desktop::lifecycle::Guest for QuickNotes {
    fn on_activate(_reason_json: String) -> Result<(), String> {
        zhuye::desktop::host_context::log("info", "quick-notes activated");
        Ok(())
    }

    fn on_event(_event_json: String) -> Result<(), String> {
        Ok(())
    }

    fn on_deactivate() -> Result<(), String> {
        Ok(())
    }
}

impl exports::zhuye::desktop::views::Guest for QuickNotes {
    fn render_view(_view_id: String, _ctx_json: String) -> Result<String, String> {
        let count = zhuye::desktop::host_context::kv_get("count").unwrap_or_else(|| "0".into());
        Ok(serde_json::json!({
            "type": "column",
            "id": "root",
            "gap": 10.0,
            "padding": 4.0,
            "align": "stretch",
            "children": [
                { "type": "heading", "id": "h", "text": "Quick Notes (Rust WASM)", "level": 2 },
                { "type": "text", "id": "cnt", "text": format!("已保存便签计数：{count}"), "tone": "muted" },
                {
                    "type": "button",
                    "id": "inc",
                    "label": "计数 +1",
                    "primary": true,
                    "on_click": { "action": "emit", "action_id": "increment", "payload": {} }
                }
            ]
        })
        .to_string())
    }

    fn on_action(view_id: String, action_id: String, _payload_json: String) -> Result<String, String> {
        if action_id == "increment" {
            let next: u64 = zhuye::desktop::host_context::kv_get("count")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
                + 1;
            zhuye::desktop::host_context::kv_set("count", &next.to_string())?;
            let _ = zhuye::desktop::host_ui::set_status_item(
                "counter",
                &serde_json::json!({ "text": format!("Notes: {next}"), "icon": "file", "tone": "accent" }).to_string(),
            );
            return Self::render_view(view_id, "{}".into());
        }
        Ok("{}".into())
    }
}

impl exports::zhuye::desktop::commands::Guest for QuickNotes {
    fn invoke(command_id: String, _args_json: String) -> Result<String, String> {
        if command_id == "quick-add" {
            zhuye::desktop::host_ui::open_view("notes-panel")?;
        }
        Ok("{}".into())
    }
}

impl exports::zhuye::desktop::providers::Guest for QuickNotes {
    fn mention(_prefix: String, _query_json: String) -> Result<String, String> {
        Ok("[]".into())
    }

    fn render_fence(_lang: String, _content: String, _meta_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }

    fn render_tool_card(_tool_name: String, _payload_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }

    fn render_custom_card(_kind: String, _payload_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }
}

export!(QuickNotes);
