//! 桌面进程内原生 Agent 浏览器工具集（交互、高阶网页操控、整页截图/PDF 与跨域子帧求值）。

use std::path::PathBuf;

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserTabId;
use zhuye_protocol::{PermissionMode, RiskLevel};
use zhuye_tools::{Tool, ToolContext, ToolError, ToolOutput};

use super::{err_text, ok_text, policy_from_env};
use crate::browser_backend::driver;
use crate::browser_backend::driver_debug;
use crate::browser_backend::engine::BrowserEngine;
use crate::browser_backend::input::BrowserInputEvent;
use crate::domain::browser::policy::{assess_interaction_risk, validate_upload_files};
use crate::domain::browser::snapshot::AxRefEntry;
use crate::state::MinimalAgent;

/// 4. `browser_interact`：点击、双击、右键、填写、输入、快捷键、滚动、悬停、拖拽、下拉选择与文件上传。
pub struct BrowserInteractTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserInteractTool {
    fn name(&self) -> &str {
        "browser_interact"
    }

    fn description(&self) -> &str {
        "在内置浏览器执行真实用户级输入与高阶 DOM 操控：click / double_click / right_click / fill / type / press / scroll / hover / drag / select_option / upload_file。支持 [ref=eN] 或 CSS 选择器 selector（穿透 Shadow DOM）与可选 frame_id（穿透跨域 iframe）。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "click", "double_click", "right_click", "fill", "type",
                        "press", "scroll", "hover", "drag", "select_option", "upload_file"
                    ]
                },
                "ref": { "type": "string", "description": "元素引用 ID（如 e12 或 [ref=e12]）" },
                "selector": { "type": "string", "description": "可选 CSS 选择器（穿透 Shadow DOM）" },
                "text": { "type": "string", "description": "fill / type 填入的文本" },
                "value": { "type": "string", "description": "select_option 要选中的 value 或选项文本" },
                "files": { "type": "array", "items": { "type": "string" }, "description": "upload_file 上传路径列表" },
                "keys": { "type": "string", "description": "press 按键，如 Enter / Tab / cmd+a" },
                "x": { "type": "number", "description": "可选起点归一化 X (0..1)" },
                "y": { "type": "number", "description": "可选起点归一化 Y (0..1)" },
                "to_x": { "type": "number", "description": "drag 终点归一化 X (0..1)" },
                "to_y": { "type": "number", "description": "drag 终点归一化 Y (0..1)" },
                "to_ref": { "type": "string", "description": "drag 终点目标元素 ref" },
                "dx": { "type": "number" },
                "dy": { "type": "number" },
                "frame_id": { "type": "string", "description": "可选跨域子帧 ID 或 URL 子串" },
                "tab_id": { "type": "string" }
            },
            "required": ["action"]
        })
    }

    fn action_permission(&self, args: &Value) -> PermissionMode {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        assess_interaction_risk(action, "", None, &policy_from_env()).permission
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let hint = args
            .get("ref")
            .and_then(Value::as_str)
            .or_else(|| args.get("text").and_then(Value::as_str))
            .or_else(|| args.get("selector").and_then(Value::as_str));
        assess_interaction_risk(action, "", hint, &policy_from_env()).risk
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let action =
            args.get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArgs {
                    message: "缺少 action 参数".into(),
                })?;
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let ref_str = args.get("ref").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let (_, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), true)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };
        let session_id = match actuator
            .resolve_subframe_session(&tab_id, args.get("frame_id").and_then(Value::as_str))
            .await
        {
            Ok(s) => s,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        let cached_entry = if let Some(r) = ref_str {
            match actuator.cached_ref_and_url(&tab_id, r).await {
                Ok((entry, url)) => {
                    let policy = actuator.policy().await;
                    let risk = assess_interaction_risk(action, &url, Some(&entry.name), &policy);
                    if risk.permission == PermissionMode::Deny {
                        return Ok(err_text("安全策略禁止此操作", json!({"policy": "denied"})));
                    }
                    Some(entry)
                }
                Err(e) => return Ok(err_text(e, json!({"tab_id": tab_id.as_str()}))),
            }
        } else {
            None
        };
        let to_entry = if let Some(tr) = args.get("to_ref").and_then(Value::as_str) {
            actuator
                .cached_ref_and_url(&tab_id, tr)
                .await
                .ok()
                .map(|(e, _)| e)
        } else {
            None
        };

        let validated_files: Vec<PathBuf> = if action == "upload_file" {
            let raw: Vec<String> = args
                .get("files")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            match validate_upload_files(&raw, Some(&self.agent.workspace())) {
                Ok(f) => f,
                Err(e) => return Ok(err_text(e, json!({"policy": "denied"}))),
            }
        } else {
            Vec::new()
        };

        let cursor_hint = args
            .get("x")
            .and_then(Value::as_f64)
            .zip(args.get("y").and_then(Value::as_f64));
        let tid_op = tab_id.clone();
        let action_s = action.to_string();
        let args_c = args.clone();
        let label = format!(
            "{action}{}",
            ref_str.map_or(String::new(), |r| format!(" {r}"))
        );

        let res = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                label,
                cursor_hint,
                move |engine| async move {
                    run_interact_action(
                        engine.as_ref(),
                        &tid_op,
                        session_id.as_deref(),
                        &action_s,
                        &args_c,
                        cached_entry.as_ref(),
                        to_entry.as_ref(),
                        &validated_files,
                        cursor_hint,
                    )
                    .await
                },
            )
            .await;

        match res {
            Ok(msg) => Ok(ok_text(
                msg,
                json!({"tab_id": tab_id.as_str(), "action": action}),
            )),
            Err(e) => Ok(err_text(
                e,
                json!({"tab_id": tab_id.as_str(), "action": action}),
            )),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_interact_action(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    action: &str,
    args: &Value,
    cached_entry: Option<&AxRefEntry>,
    to_entry: Option<&AxRefEntry>,
    validated_files: &[PathBuf],
    cursor_hint: Option<(f64, f64)>,
) -> Result<String, String> {
    let selector = args.get("selector").and_then(Value::as_str);
    match action {
        "click" | "double_click" | "right_click" => {
            let (nx, ny) = resolve_point(
                engine,
                tab_id,
                session_id,
                cached_entry,
                selector,
                cursor_hint,
            )
            .await?;
            let (btn, cnt) = match action {
                "double_click" => ("left", 2),
                "right_click" => ("right", 1),
                _ => ("left", 1),
            };
            driver::click_norm(engine, tab_id, nx, ny, btn, cnt).await?;
            Ok(format!("已执行 {action} ({nx:.3}, {ny:.3})"))
        }
        "hover" => {
            let (nx, ny) = resolve_point(
                engine,
                tab_id,
                session_id,
                cached_entry,
                selector,
                cursor_hint,
            )
            .await?;
            engine
                .dispatch_input(
                    tab_id,
                    BrowserInputEvent::MouseMove {
                        x: nx,
                        y: ny,
                        modifiers: 0,
                    },
                )
                .await?;
            Ok(format!("已悬停 ({nx:.3}, {ny:.3})"))
        }
        "drag" => {
            let from = resolve_point(
                engine,
                tab_id,
                session_id,
                cached_entry,
                selector,
                cursor_hint,
            )
            .await?;
            let to_hint = args
                .get("to_x")
                .and_then(Value::as_f64)
                .zip(args.get("to_y").and_then(Value::as_f64));
            let to = resolve_point(engine, tab_id, session_id, to_entry, None, to_hint).await?;
            driver_debug::drag_norm(engine, tab_id, from, to, 12).await?;
            Ok(format!(
                "已拖拽 ({:.3},{:.3}) -> ({:.3},{:.3})",
                from.0, from.1, to.0, to.1
            ))
        }
        "fill" | "type" => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or("");
            if let Some(entry) = cached_entry {
                let (nx, ny) =
                    driver::fill_ref(engine, tab_id, entry, text, action == "fill").await?;
                Ok(format!(
                    "已在 [ref={}] ({nx:.3}, {ny:.3}) 输入文本",
                    entry.ref_id
                ))
            } else if let Some(sel) = selector {
                let (nx, ny) =
                    driver_debug::resolve_selector_norm_center(engine, tab_id, session_id, sel)
                        .await?;
                driver::click_norm(engine, tab_id, nx, ny, "left", 1).await?;
                if action == "fill" {
                    let _ = driver::press_keys(
                        engine,
                        tab_id,
                        if cfg!(target_os = "macos") {
                            "cmd+a"
                        } else {
                            "ctrl+a"
                        },
                    )
                    .await;
                    let _ = driver::press_keys(engine, tab_id, "Backspace").await;
                }
                engine
                    .dispatch_input(tab_id, BrowserInputEvent::InsertText { text: text.into() })
                    .await?;
                Ok(format!("已在 selector={sel} ({nx:.3}, {ny:.3}) 输入文本"))
            } else if action == "type" {
                engine
                    .dispatch_input(tab_id, BrowserInputEvent::InsertText { text: text.into() })
                    .await?;
                Ok("已输入文本".to_string())
            } else {
                Err("fill 需要提供 ref 或 selector".to_string())
            }
        }
        "select_option" => {
            let val = args.get("value").and_then(Value::as_str).unwrap_or("");
            let chosen = driver_debug::select_option_in_session(
                engine,
                tab_id,
                session_id,
                cached_entry.and_then(|e| e.backend_node_id),
                selector,
                val,
            )
            .await?;
            Ok(format!("已选中下拉项: {chosen}"))
        }
        "upload_file" => {
            let cnt = driver_debug::upload_files_to_input(
                engine,
                tab_id,
                session_id,
                cached_entry.and_then(|e| e.backend_node_id),
                selector,
                validated_files,
            )
            .await?;
            Ok(format!("已向文件控件注入 {cnt} 个本地文件"))
        }
        "press" => {
            let keys = args
                .get("keys")
                .and_then(Value::as_str)
                .ok_or_else(|| "press 缺 keys".to_string())?;
            driver::press_keys(engine, tab_id, keys).await?;
            Ok(format!("已按下 {keys}"))
        }
        "scroll" => {
            let (nx, ny) = cursor_hint.unwrap_or((0.5, 0.5));
            let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
            let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(400.0);
            engine
                .dispatch_input(
                    tab_id,
                    BrowserInputEvent::MouseWheel {
                        x: nx,
                        y: ny,
                        delta_x: dx,
                        delta_y: dy,
                        modifiers: 0,
                    },
                )
                .await?;
            Ok(format!("已滚动 (dx={dx}, dy={dy})"))
        }
        other => Err(format!("不支持的交互动作: {other}")),
    }
}

async fn resolve_point(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    entry: Option<&AxRefEntry>,
    selector: Option<&str>,
    cursor_hint: Option<(f64, f64)>,
) -> Result<(f64, f64), String> {
    if let Some(ent) = entry {
        return driver::resolve_ref_norm_center(engine, tab_id, ent).await;
    }
    if let Some(sel) = selector {
        return driver_debug::resolve_selector_norm_center(engine, tab_id, session_id, sel).await;
    }
    cursor_hint.ok_or_else(|| "操作需要提供 ref、selector 或归一化 (x, y) 坐标".to_string())
}
