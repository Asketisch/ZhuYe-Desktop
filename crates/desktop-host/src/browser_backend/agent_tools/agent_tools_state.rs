//! 全能网页状态与网络拦截工具：`browser_storage`（Cookie/Storage/InitScript）与 `browser_route`（Mock API/改 Header/屏蔽请求）。

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_protocol::{PermissionMode, RiskLevel};
use zhuye_tools::{Tool, ToolContext, ToolError, ToolOutput};

use super::{err_text, ok_text};
use crate::browser_backend::cdp_diagnostics::RouteRule;
use crate::browser_backend::driver_debug;
use crate::state::MinimalAgent;

/// 11. `browser_storage`：读写 Cookie（含 `HttpOnly`）、`localStorage` 以及注入新页面预加载脚本。
pub struct BrowserStorageTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserStorageTool {
    fn name(&self) -> &str {
        "browser_storage"
    }

    fn description(&self) -> &str {
        "管理当前页面会话存储：get_cookies / set_cookie / clear_cookies / get_local_storage / set_local_storage / clear_storage / add_init_script（页面加载前注入脚本当类似 Playwright addInitScript）。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": [
                        "get_cookies",
                        "set_cookie",
                        "clear_cookies",
                        "get_local_storage",
                        "set_local_storage",
                        "clear_storage",
                        "add_init_script"
                    ]
                },
                "name": { "type": "string", "description": "Cookie 或 localStorage 键名" },
                "value": { "type": "string", "description": "Cookie 或 localStorage 值" },
                "url": { "type": "string", "description": "set_cookie 可选绑定 URL" },
                "domain": { "type": "string", "description": "set_cookie 可选域名" },
                "script": { "type": "string", "description": "add_init_script 注入脚本" },
                "tab_id": { "type": "string" }
            },
            "required": ["action"]
        })
    }

    fn action_permission(&self, args: &Value) -> PermissionMode {
        match args.get("action").and_then(Value::as_str) {
            Some("get_cookies" | "get_local_storage") => PermissionMode::Auto,
            Some("add_init_script") => PermissionMode::Prompt,
            _ => PermissionMode::Auto,
        }
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        match args.get("action").and_then(Value::as_str) {
            Some("get_cookies" | "get_local_storage") => RiskLevel::Low,
            Some("add_init_script") => RiskLevel::High,
            _ => RiskLevel::Medium,
        }
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let action =
            args.get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArgs {
                    message: "缺少 action 参数".into(),
                })?;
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

        let tid_op = tab_id.clone();
        let action_s = action.to_string();
        let args_c = args.clone();
        let res = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                format!("存储控制: {action}"),
                None,
                move |engine| async move {
                    match action_s.as_str() {
                        "get_cookies" => {
                            let val = engine
                                .send_cdp(&tid_op, "Network.getCookies", json!({}))
                                .await?;
                            Ok(serde_json::to_string_pretty(&val).unwrap_or_default())
                        }
                        "set_cookie" => {
                            let name = args_c.get("name").and_then(Value::as_str).unwrap_or("");
                            let value = args_c.get("value").and_then(Value::as_str).unwrap_or("");
                            let mut p = json!({ "name": name, "value": value, "path": "/" });
                            if let Some(u) = args_c.get("url").and_then(Value::as_str) {
                                p["url"] = json!(u);
                            } else if let Some(d) = args_c.get("domain").and_then(Value::as_str) {
                                p["domain"] = json!(d);
                            } else {
                                let href = driver_debug::eval_in_session(
                                    engine.as_ref(),
                                    &tid_op,
                                    None,
                                    "window.location.href",
                                )
                                .await
                                .ok()
                                .and_then(|v| v.as_str().map(str::to_string))
                                .unwrap_or_else(|| "http://localhost/".into());
                                p["url"] = json!(href);
                            }
                            engine.send_cdp(&tid_op, "Network.setCookie", p).await?;
                            Ok(format!("已写入 Cookie: {name}"))
                        }
                        "clear_cookies" => {
                            engine
                                .send_cdp(&tid_op, "Network.clearBrowserCookies", json!({}))
                                .await?;
                            Ok("已清理当前上下文 Cookies".to_string())
                        }
                        "get_local_storage" => {
                            let val = driver_debug::eval_in_session(
                                engine.as_ref(),
                                &tid_op,
                                None,
                                "JSON.stringify(Object.fromEntries(Object.entries(localStorage)))",
                            )
                            .await?;
                            Ok(val.as_str().unwrap_or("{}").to_string())
                        }
                        "set_local_storage" => {
                            let k = serde_json::to_string(
                                args_c.get("name").and_then(Value::as_str).unwrap_or(""),
                            )
                            .unwrap_or_default();
                            let v = serde_json::to_string(
                                args_c.get("value").and_then(Value::as_str).unwrap_or(""),
                            )
                            .unwrap_or_default();
                            driver_debug::eval_in_session(
                                engine.as_ref(),
                                &tid_op,
                                None,
                                &format!("localStorage.setItem({k}, {v}); true"),
                            )
                            .await?;
                            Ok(format!("已写入 localStorage[{k}]"))
                        }
                        "clear_storage" => {
                            driver_debug::eval_in_session(
                                engine.as_ref(),
                                &tid_op,
                                None,
                                "localStorage.clear(); sessionStorage.clear(); true",
                            )
                            .await?;
                            Ok("已清空 localStorage 与 sessionStorage".to_string())
                        }
                        "add_init_script" => {
                            let script = args_c.get("script").and_then(Value::as_str).unwrap_or("");
                            let out = engine
                                .send_cdp(
                                    &tid_op,
                                    "Page.addScriptToEvaluateOnNewDocument",
                                    json!({ "source": script }),
                                )
                                .await?;
                            Ok(format!("已注册页面预加载脚本: {out}"))
                        }
                        other => Err(format!("未知 storage 动作: {other}")),
                    }
                },
            )
            .await;

        match res {
            Ok(msg) => Ok(ok_text(msg, json!({ "tab_id": tab_id.as_str() }))),
            Err(e) => Ok(err_text(e, json!({ "tab_id": tab_id.as_str() }))),
        }
    }
}

/// 12. `browser_route`：基于 CDP `Fetch.enable` 的请求拦截、Mock API 响应与资源屏蔽（对标 `page.route`）。
pub struct BrowserRouteTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserRouteTool {
    fn name(&self) -> &str {
        "browser_route"
    }

    fn description(&self) -> &str {
        "注册或管理网页网络拦截规则（等价 Playwright page.route）：可按 URL 模式（支持 * 通配）Mock JSON/文本响应体与状态码，或屏蔽指定资源请求。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "add", "remove", "clear"] },
                "rule_id": { "type": "string", "description": "规则 ID（add 时可选自动生成，remove 时必填）" },
                "url_pattern": { "type": "string", "description": "匹配模式，如 */api/orders*" },
                "status": { "type": "integer", "default": 200 },
                "body": { "type": "string", "description": "Mock 响应体（UTF-8 字符串）" },
                "headers": { "type": "object", "description": "额外响应头键值对" },
                "block": { "type": "boolean", "default": false, "description": "是否直接阻断请求" },
                "tab_id": { "type": "string" }
            },
            "required": ["action"]
        })
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        match args.get("action").and_then(Value::as_str) {
            Some("list") => RiskLevel::Low,
            _ => RiskLevel::Medium,
        }
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let action =
            args.get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArgs {
                    message: "缺少 action 参数".into(),
                })?;
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();
        let (engine, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), true)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        let rules = match action {
            "list" => {
                actuator
                    .update_route_rules(&tab_id, None, None, false)
                    .await
            }
            "add" => {
                let pattern = args
                    .get("url_pattern")
                    .and_then(Value::as_str)
                    .unwrap_or("*")
                    .to_string();
                let rid = args
                    .get("rule_id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("route-{}", uuid::Uuid::new_v4().simple()));
                let headers = args
                    .get("headers")
                    .and_then(Value::as_object)
                    .map(|obj| {
                        obj.iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect()
                    })
                    .unwrap_or_default();
                let rule = RouteRule {
                    id: rid,
                    url_pattern: pattern,
                    status: args.get("status").and_then(Value::as_u64).map(|s| s as u16),
                    headers,
                    body: args.get("body").and_then(Value::as_str).map(str::to_string),
                    block: args.get("block").and_then(Value::as_bool).unwrap_or(false),
                };
                actuator
                    .update_route_rules(&tab_id, Some(rule), None, false)
                    .await
            }
            "remove" => {
                let rid = args.get("rule_id").and_then(Value::as_str).unwrap_or("");
                actuator
                    .update_route_rules(&tab_id, None, Some(rid), false)
                    .await
            }
            "clear" => actuator.update_route_rules(&tab_id, None, None, true).await,
            other => {
                return Err(ToolError::InvalidArgs {
                    message: format!("未知 browser_route action: {other}"),
                });
            }
        };

        let rules = match rules {
            Ok(r) => r,
            Err(e) => return Ok(err_text(e, json!({}))),
        };
        if action != "list" {
            let cdp_res = if rules.is_empty() {
                engine.send_cdp(&tab_id, "Fetch.disable", json!({})).await
            } else {
                engine
                    .send_cdp(
                        &tab_id,
                        "Fetch.enable",
                        json!({ "patterns": [{ "urlPattern": "*" }] }),
                    )
                    .await
            };
            if let Err(err) = cdp_res {
                return Ok(err_text(err, json!({ "tab_id": tab_id.as_str() })));
            }
        }
        Ok(ok_text(
            serde_json::to_string_pretty(&rules).unwrap_or_default(),
            json!({ "tab_id": tab_id.as_str(), "rule_count": rules.len() }),
        ))
    }
}
