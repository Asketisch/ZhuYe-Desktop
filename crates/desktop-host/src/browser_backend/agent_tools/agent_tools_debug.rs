//! 开发与调试级原生浏览器工具：`browser_console`、`browser_network`、`browser_wait`、`browser_emulate`。

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_protocol::{PermissionMode, RiskLevel};
use zhuye_tools::{Tool, ToolContext, ToolError, ToolOutput};

use super::{err_text, ok_text};
use crate::browser_backend::driver_emulation;
use crate::state::MinimalAgent;

const MAX_RESPONSE_BODY_CHARS: usize = 12_000;

/// 7. `browser_console`：读取结构化浏览器控制台日志与未捕获异常堆栈。
pub struct BrowserConsoleTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserConsoleTool {
    fn name(&self) -> &str {
        "browser_console"
    }

    fn description(&self) -> &str {
        "读取当前标签页的浏览器 Console 输出与未捕获 JS/TS 异常堆栈（支持 level=all/error/warning/log/exception 过滤与清空）。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "level": {
                    "type": "string",
                    "enum": ["all", "error", "warning", "log", "info", "exception"],
                    "default": "all"
                },
                "limit": { "type": "integer", "default": 50 },
                "clear": { "type": "boolean", "default": false },
                "tab_id": { "type": "string" }
            }
        })
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn risk_level(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let level = args.get("level").and_then(Value::as_str).unwrap_or("all");
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 200) as usize;
        let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let (_, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), false)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };
        let entries = actuator.query_console(&tab_id, level, limit, clear).await;
        let text = if entries.is_empty() {
            format!("Tab {tab_id} 暂无匹配级别 ({level}) 的控制台日志")
        } else {
            entries
                .iter()
                .map(|e| match &e.source {
                    Some(src) => format!("[{}] {} ({src})", e.level, e.text),
                    None => format!("[{}] {}", e.level, e.text),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(ok_text(
            text,
            json!({ "tab_id": tab_id.as_str(), "count": entries.len() }),
        ))
    }
}

/// 8. `browser_network`：检视 HTTP/XHR/Fetch 请求列表与拉取指定 `request_id` 的完整响应体。
pub struct BrowserNetworkTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserNetworkTool {
    fn name(&self) -> &str {
        "browser_network"
    }

    fn description(&self) -> &str {
        "检视最近的网络请求（状态码/方法/MIME/失败与 CORS 错误），或传入 request_id 直接调用 Network.getResponseBody 读取接口响应正文。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "url_contains": { "type": "string", "description": "按 URL 子串过滤" },
                "status_min": { "type": "integer", "description": "仅保留 HTTP 状态码 >= 该值的请求" },
                "failed_only": { "type": "boolean", "default": false, "description": "仅显示 4xx/5xx 或网络失败请求" },
                "request_id": { "type": "string", "description": "传入具体 requestId 拉取该请求的响应正文" },
                "limit": { "type": "integer", "default": 40 },
                "tab_id": { "type": "string" }
            }
        })
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn risk_level(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();
        let (engine, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), false)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        if let Some(req_id) = args.get("request_id").and_then(Value::as_str) {
            let reply = engine
                .send_cdp(
                    &tab_id,
                    "Network.getResponseBody",
                    json!({ "requestId": req_id }),
                )
                .await;
            return match reply {
                Ok(val) => {
                    let body = val.get("body").and_then(Value::as_str).unwrap_or("");
                    let encoded = val
                        .get("base64Encoded")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut preview: String = body.chars().take(MAX_RESPONSE_BODY_CHARS).collect();
                    if body.chars().count() > MAX_RESPONSE_BODY_CHARS {
                        preview.push_str("\n…(响应正文过长已截断)");
                    }
                    Ok(ok_text(
                        format!("requestId={req_id} base64Encoded={encoded}\n\n{preview}"),
                        json!({ "tab_id": tab_id.as_str(), "request_id": req_id }),
                    ))
                }
                Err(e) => Ok(err_text(e, json!({ "request_id": req_id }))),
            };
        }

        let url_contains = args.get("url_contains").and_then(Value::as_str);
        let status_min = args.get("status_min").and_then(Value::as_i64);
        let failed_only = args
            .get("failed_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(40)
            .clamp(1, 200) as usize;

        let entries = actuator
            .query_network(&tab_id, url_contains, status_min, failed_only, limit)
            .await;
        let text = if entries.is_empty() {
            format!("Tab {tab_id} 暂无匹配的网络请求记录")
        } else {
            entries
                .iter()
                .map(|n| {
                    let st = n.status.map_or_else(
                        || {
                            if n.failed {
                                format!("FAILED({})", n.error_text.as_deref().unwrap_or("err"))
                            } else {
                                "PENDING".to_string()
                            }
                        },
                        |s| format!("{s} {}", n.status_text),
                    );
                    format!(
                        "[{}] {} {} -> {} | id={}",
                        n.resource_type, n.method, n.url, st, n.request_id
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(ok_text(
            text,
            json!({ "tab_id": tab_id.as_str(), "count": entries.len() }),
        ))
    }
}

/// 9. `browser_wait`：Playwright 风格 Auto-Wait（等待选择器可见、文本、URL、网络空闲或 JS 条件）。
pub struct BrowserWaitTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserWaitTool {
    fn name(&self) -> &str {
        "browser_wait"
    }

    fn description(&self) -> &str {
        "阻塞等待页面条件成立：selector（CSS 选择器可见且穿透 Shadow DOM）、text（页面包含文本）、url_contains、network_idle（毫秒无在途请求）或自定义 js 条件，解决 HMR/异步渲染竞态。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "kind": {
                    "type": "string",
                    "enum": ["selector", "text", "url_contains", "network_idle", "js"],
                    "description": "等待条件类型"
                },
                "value": { "type": "string", "description": "条件值（network_idle 时可传静默毫秒数如 400）" },
                "timeout_ms": { "type": "integer", "default": 5000 },
                "frame_id": { "type": "string", "description": "可选跨域子帧 ID 或 URL 子串" },
                "tab_id": { "type": "string" }
            },
            "required": ["kind"]
        })
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn risk_level(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Low
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let kind =
            args.get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArgs {
                    message: "缺少 kind 参数".into(),
                })?;
        let value = args.get("value").and_then(Value::as_str).unwrap_or("");
        let timeout_ms = args
            .get("timeout_ms")
            .and_then(Value::as_u64)
            .unwrap_or(5000);
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let frame_sel = args.get("frame_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let (_, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), false)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };
        let session_id = match actuator.resolve_subframe_session(&tab_id, frame_sel).await {
            Ok(s) => s,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        let act_c = actuator.clone();
        let tid_op = tab_id.clone();
        let kind_s = kind.to_string();
        let val_s = value.to_string();
        let res = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                format!("等待条件 {kind}"),
                None,
                move |engine| async move {
                    driver_emulation::wait_condition(
                        &act_c,
                        engine.as_ref(),
                        &tid_op,
                        session_id.as_deref(),
                        &kind_s,
                        &val_s,
                        timeout_ms,
                    )
                    .await
                },
            )
            .await;

        match res {
            Ok(msg) => Ok(ok_text(msg, json!({ "tab_id": tab_id.as_str() }))),
            Err(e) => Ok(err_text(e, json!({ "tab_id": tab_id.as_str() }))),
        }
    }
}

/// 10. `browser_emulate`：设备视口、DPR、`prefers-color-scheme` 暗亮主题与离线网络仿真。
pub struct BrowserEmulateTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserEmulateTool {
    fn name(&self) -> &str {
        "browser_emulate"
    }

    fn description(&self) -> &str {
        "切换响应式设备尺寸（mobile/tablet/desktop/reset 或自定义 width/height/device_scale_factor）、深浅色媒体查询（dark/light）与离线网络仿真。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "preset": { "type": "string", "enum": ["desktop", "tablet", "mobile", "reset"] },
                "width": { "type": "integer" },
                "height": { "type": "integer" },
                "device_scale_factor": { "type": "number" },
                "color_scheme": { "type": "string", "enum": ["dark", "light", "no-preference"] },
                "offline": { "type": "boolean" },
                "tab_id": { "type": "string" }
            }
        })
    }

    fn action_permission(&self, _args: &Value) -> PermissionMode {
        PermissionMode::Auto
    }

    fn risk_level(&self, _args: &Value) -> RiskLevel {
        RiskLevel::Medium
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();
        let (_, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), true)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        let preset = args
            .get("preset")
            .and_then(Value::as_str)
            .map(str::to_string);
        let width = args.get("width").and_then(Value::as_u64).map(|v| v as u32);
        let height = args.get("height").and_then(Value::as_u64).map(|v| v as u32);
        let dpr = args.get("device_scale_factor").and_then(Value::as_f64);
        let scheme = args
            .get("color_scheme")
            .and_then(Value::as_str)
            .map(str::to_string);
        let offline = args.get("offline").and_then(Value::as_bool);
        let tid_op = tab_id.clone();

        let res = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                "应用设备与媒体仿真",
                None,
                move |engine| async move {
                    driver_emulation::apply_emulation(
                        engine.as_ref(),
                        &tid_op,
                        preset.as_deref(),
                        width,
                        height,
                        dpr,
                        scheme.as_deref(),
                        offline,
                    )
                    .await
                },
            )
            .await;

        match res {
            Ok(msg) => Ok(ok_text(msg, json!({ "tab_id": tab_id.as_str() }))),
            Err(e) => Ok(err_text(e, json!({ "tab_id": tab_id.as_str() }))),
        }
    }
}
