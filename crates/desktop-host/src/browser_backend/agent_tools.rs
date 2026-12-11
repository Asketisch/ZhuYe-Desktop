//! 桌面进程内原生 Agent 浏览器工具集（对标 `browser_viewer` Actuator + CDP 直控）。
//!
//! 直接复用宿主机 [`BrowserActuator`] 与 [`BrowserViewerTabDriver`]，零子进程派生、
//! 零 stdio MCP 中转；全部工具经 `ToolRegistry::register_runtime_tool` 注册并受
//! `FloorEnforcingTool`、`ApprovalGate`（高危 Parked Op 确认）与 URL 安全策略保护。

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserTabId;
use zhuye_protocol::{ContentBlock, PermissionMode, RiskLevel};
use zhuye_tools::{PermissionTarget, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};

use super::agent_tools_capture::{BrowserEvalTool, BrowserScreenshotTool};
use super::agent_tools_debug::{
    BrowserConsoleTool, BrowserEmulateTool, BrowserNetworkTool, BrowserWaitTool,
};
use super::agent_tools_interact::BrowserInteractTool;
use super::agent_tools_playwright::BrowserPlaywrightTool;
use super::agent_tools_state::{BrowserRouteTool, BrowserStorageTool};
use super::driver;
use super::driver_debug;
use super::nav::normalize_url;
use crate::domain::browser::policy::{
    BrowserPolicyConfig, UrlPolicyVerdict, assess_navigation_risk, evaluate_url_policy,
};
use crate::state::MinimalAgent;

const DISABLE_NATIVE_BROWSER_ENV: &str = "ZHUYE_DISABLE_NATIVE_BROWSER";

pub(super) fn ok_text(text: impl Into<String>, meta: Value) -> ToolOutput {
    ToolOutput {
        content: vec![ContentBlock::text(text)],
        is_error: false,
        metadata: meta,
        elapsed_ms: 0,
    }
}

pub(super) fn err_text(text: impl Into<String>, meta: Value) -> ToolOutput {
    ToolOutput {
        content: vec![ContentBlock::text(text)],
        is_error: true,
        metadata: meta,
        elapsed_ms: 0,
    }
}

pub(super) fn policy_from_env() -> BrowserPolicyConfig {
    BrowserPolicyConfig::default()
}

/// 将桌面内置原生浏览器工具注册进共享 `ToolRegistry`。
pub fn register_native_browser_tools(tools: &Arc<ToolRegistry>, agent: &MinimalAgent) {
    if std::env::var(DISABLE_NATIVE_BROWSER_ENV).as_deref() == Ok("1") {
        return;
    }
    let list: [Arc<dyn Tool>; 13] = [
        Arc::new(BrowserTabsTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserNavigateTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserSnapshotTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserInteractTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserScreenshotTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserEvalTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserConsoleTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserNetworkTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserWaitTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserEmulateTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserStorageTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserRouteTool {
            agent: agent.clone(),
        }),
        Arc::new(BrowserPlaywrightTool {
            agent: agent.clone(),
        }),
    ];
    for tool in list {
        tools.register_runtime_tool(tool);
    }
}

/// 1. `browser_tabs`：多标签页列表 / 新建 / 切换 / 停泊 / 关闭。
pub struct BrowserTabsTool {
    agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserTabsTool {
    fn name(&self) -> &str {
        "browser_tabs"
    }

    fn description(&self) -> &str {
        "管理桌面内置浏览器的标签页：list（列出全部标签页与租约状态）、open（新建并打开 URL）、switch（切换激活标签页）、park（停泊标签页保活省电）、close（关闭标签页）。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "open", "switch", "park", "close"],
                    "description": "标签页操作类型"
                },
                "tab_id": {
                    "type": "string",
                    "description": "目标标签页 ID（switch / park / close 时需要）"
                },
                "url": {
                    "type": "string",
                    "description": "新建标签页的初始 URL（open 时可选）"
                }
            },
            "required": ["action"]
        })
    }

    fn action_permission(&self, _args: &Value) -> PermissionMode {
        PermissionMode::Auto
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        match args.get("action").and_then(Value::as_str) {
            Some("list") => RiskLevel::Low,
            Some("open") => args
                .get("url")
                .and_then(Value::as_str)
                .map(|u| assess_navigation_risk(&normalize_url(u), &policy_from_env()).risk)
                .unwrap_or(RiskLevel::Medium),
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
        let actuator = self.agent.browser_actuator();
        let sid = ctx.session_id.to_string();

        match action {
            "list" => {
                let snap = actuator.snapshot().await;
                let text = serde_json::to_string_pretty(&snap).unwrap_or_default();
                Ok(ok_text(text, json!({"action": "list"})))
            }
            "open" => {
                let raw_url = args.get("url").and_then(Value::as_str);
                let url = raw_url.map(normalize_url);
                if let Some(ref u) = url {
                    let policy = actuator.policy().await;
                    if let UrlPolicyVerdict::Deny(reason) = evaluate_url_policy(u, &policy) {
                        return Ok(err_text(
                            format!("策略禁止打开该 URL: {reason}"),
                            json!({"policy": "denied"}),
                        ));
                    }
                }
                match actuator
                    .open_tab(&self.agent, Some(sid), url.as_deref())
                    .await
                {
                    Ok(tab) => Ok(ok_text(
                        serde_json::to_string_pretty(&tab).unwrap_or_default(),
                        json!({"tab_id": tab.tab_id.as_str()}),
                    )),
                    Err(e) => Ok(err_text(e, json!({"action": "open"}))),
                }
            }
            "switch" | "park" | "close" => {
                let raw_id = args.get("tab_id").and_then(Value::as_str).ok_or_else(|| {
                    ToolError::InvalidArgs {
                        message: format!("{action} 操作需要提供 tab_id"),
                    }
                })?;
                let tid = BrowserTabId::new(raw_id);
                let res = match action {
                    "switch" => actuator.activate_tab(&self.agent, &tid).await,
                    "park" => actuator.park_tab(&self.agent, Some(&tid)).await,
                    _ => actuator.close_tab(&self.agent, &tid).await,
                };
                match res {
                    Ok(snap) => Ok(ok_text(
                        serde_json::to_string_pretty(&snap).unwrap_or_default(),
                        json!({"tab_id": raw_id, "action": action}),
                    )),
                    Err(e) => Ok(err_text(e, json!({"tab_id": raw_id}))),
                }
            }
            other => Err(ToolError::InvalidArgs {
                message: format!("未知 browser_tabs action: {other}"),
            }),
        }
    }
}

/// 2. `browser_navigate`：导航 / 后退 / 前进 / 刷新 / 停止加载。
pub struct BrowserNavigateTool {
    agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserNavigateTool {
    fn name(&self) -> &str {
        "browser_navigate"
    }

    fn description(&self) -> &str {
        "控制内置浏览器导航：goto（访问 URL）、back（后退）、forward（前进）、reload（刷新）、stop（停止加载）。若面板停留在用户接管状态将返回 USER_TAKEOVER。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["goto", "back", "forward", "reload", "stop"],
                    "default": "goto"
                },
                "url": {
                    "type": "string",
                    "description": "目标 URL（action=goto 时必填）"
                },
                "tab_id": {
                    "type": "string",
                    "description": "可选标签页 ID，缺省自动使用当前会话关联页或激活页"
                }
            }
        })
    }

    fn permission_target<'a>(&self, args: &'a Value) -> Option<PermissionTarget<'a>> {
        args.get("url")
            .and_then(Value::as_str)
            .map(PermissionTarget::Literal)
    }

    fn action_permission(&self, args: &Value) -> PermissionMode {
        if let Some(url) = args.get("url").and_then(Value::as_str) {
            return assess_navigation_risk(&normalize_url(url), &policy_from_env()).permission;
        }
        PermissionMode::Auto
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        if let Some(url) = args.get("url").and_then(Value::as_str) {
            return assess_navigation_risk(&normalize_url(url), &policy_from_env()).risk;
        }
        RiskLevel::Medium
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("goto");
        let req_tab = args.get("tab_id").and_then(Value::as_str);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let target_url = if action == "goto" {
            let raw =
                args.get("url")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ToolError::InvalidArgs {
                        message: "goto 动作缺少 url 参数".into(),
                    })?;
            let normalized = normalize_url(raw);
            let policy = actuator.policy().await;
            if let UrlPolicyVerdict::Deny(reason) = evaluate_url_policy(&normalized, &policy) {
                return Ok(err_text(
                    format!("URL 策略拦截: {reason}"),
                    json!({"policy": "denied", "url": normalized}),
                ));
            }
            Some(normalized)
        } else {
            None
        };

        let (_, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), true)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({"action": action}))),
        };

        let label = match &target_url {
            Some(u) => format!("导航至 {u}"),
            None => format!("页面导航: {action}"),
        };
        let tid_for_op = tab_id.clone();
        let action_owned = action.to_string();

        let outcome = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                label,
                None,
                move |engine| async move {
                    match action_owned.as_str() {
                        "goto" => {
                            let u = target_url.unwrap_or_default();
                            let meta = driver::navigate(engine.as_ref(), &tid_for_op, &u).await?;
                            Ok(Some(meta))
                        }
                        "back" => Ok(Some(
                            driver::history_step(engine.as_ref(), &tid_for_op, -1).await?,
                        )),
                        "forward" => Ok(Some(
                            driver::history_step(engine.as_ref(), &tid_for_op, 1).await?,
                        )),
                        "reload" => Ok(Some(driver::reload(engine.as_ref(), &tid_for_op).await?)),
                        "stop" => {
                            driver::stop_loading(engine.as_ref(), &tid_for_op).await?;
                            Ok(None)
                        }
                        other => Err(format!("不支持的导航动作: {other}")),
                    }
                },
            )
            .await;

        match outcome {
            Ok(Some(meta)) => {
                let text = format!(
                    "已就绪\nURL: {}\nTitle: {}\nCanBack: {}, CanForward: {}",
                    meta.url, meta.title, meta.can_go_back, meta.can_go_forward
                );
                let out_meta = json!({
                    "tab_id": tab_id.as_str(),
                    "url": meta.url,
                    "title": meta.title,
                });
                actuator.update_tab_meta(&self.agent, &tab_id, meta).await;
                Ok(ok_text(text, out_meta))
            }
            Ok(None) => Ok(ok_text(
                "已停止页面加载",
                json!({"tab_id": tab_id.as_str()}),
            )),
            Err(e) => Ok(err_text(e, json!({"tab_id": tab_id.as_str()}))),
        }
    }
}

/// 3. `browser_snapshot`：读取可及性树（带 `[ref=eN]` 引用）及控制台/网络错误摘要。
pub struct BrowserSnapshotTool {
    agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserSnapshotTool {
    fn name(&self) -> &str {
        "browser_snapshot"
    }

    fn description(&self) -> &str {
        "读取当前页面的可及性结构快照，为所有可交互元素分配 [ref=eN] 引用（用于后续 browser_interact 点击或填写），同时附带最近的控制台与网络错误日志。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "tab_id": { "type": "string", "description": "可选标签页 ID" },
                "frame_id": { "type": "string", "description": "可选跨域子帧 ID 或 URL 子串（默认主文档）" },
                "max_lines": { "type": "integer", "description": "最多返回行数，默认 220" }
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
        let max_lines = args
            .get("max_lines")
            .and_then(Value::as_u64)
            .unwrap_or(220)
            .clamp(32, 600) as usize;
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let (engine, tab_id) = match actuator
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

        let ax = match driver_debug::capture_ax_snapshot_in_session(
            engine.as_ref(),
            &tab_id,
            session_id.as_deref(),
            max_lines,
        )
        .await
        {
            Ok(s) => s,
            Err(e) => return Ok(err_text(e, json!({"tab_id": tab_id.as_str()}))),
        };
        let meta = driver::read_page_meta(engine.as_ref(), &tab_id).await.ok();
        let (console_logs, net_errors) = actuator.diagnostics(&tab_id).await;
        let subframes = actuator.subframes_of(&tab_id).await;

        let mut text = format!(
            "Tab: {}\nURL: {}\nTitle: {}\nInteractive Refs: {}\n\n{}",
            tab_id,
            meta.as_ref().map_or("", |m| m.url.as_str()),
            meta.as_ref().map_or("", |m| m.title.as_str()),
            ax.interactive_count,
            ax.tree_text
        );
        if !subframes.is_empty() {
            text.push_str("\n\n--- Subframes (OOPIF) ---\n");
            for sf in &subframes {
                text.push_str(&format!(
                    "- [{}] {} ({})\n",
                    sf.session_id, sf.url, sf.target_type
                ));
            }
        }
        if !console_logs.is_empty() {
            text.push_str("\n\n--- Console (recent) ---\n");
            text.push_str(&console_logs.join("\n"));
        }
        if !net_errors.is_empty() {
            text.push_str("\n\n--- Network Errors (recent) ---\n");
            text.push_str(&net_errors.join("\n"));
        }

        let interactive_count = ax.interactive_count;
        actuator
            .store_tab_snapshot(
                &self.agent,
                &tab_id,
                ax,
                meta.as_ref().map(|m| m.url.clone()),
                meta.as_ref().map(|m| m.title.clone()),
            )
            .await;

        Ok(ok_text(
            text,
            json!({
                "tab_id": tab_id.as_str(),
                "interactive_count": interactive_count,
            }),
        ))
    }
}
