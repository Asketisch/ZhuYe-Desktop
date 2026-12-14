//! 桌面进程内原生 Agent 浏览器工具：截图/整页长图/PDF 导出（`browser_screenshot`）与隔离世界/子帧 JS 求值（`browser_eval`）。

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_protocol::{ContentBlock, PermissionMode, RiskLevel};
use zhuye_tools::{Tool, ToolContext, ToolError, ToolOutput};

use super::{err_text, ok_text};
use crate::browser_backend::driver;
use crate::browser_backend::driver_debug;
use crate::browser_backend::driver_emulation;
use crate::domain::browser::policy::{controlled_download_dir, resolve_download_path};
use crate::state::MinimalAgent;

/// 5. `browser_screenshot`：截取高清 PNG（可选整页 `full_page`）或导出 PDF（`export_pdf`）。
pub struct BrowserScreenshotTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserScreenshotTool {
    fn name(&self) -> &str {
        "browser_screenshot"
    }

    fn description(&self) -> &str {
        "截取内置浏览器标签页高清 PNG 画面（支持 full_page=true 整页长截图）或 export_pdf=true 导出页面 PDF 至受控下载目录。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "tab_id": { "type": "string", "description": "可选标签页 ID" },
                "full_page": { "type": "boolean", "default": false, "description": "是否滚动捕获整页长截图" },
                "export_pdf": { "type": "boolean", "default": false, "description": "是否导出为 PDF 文件" },
                "filename": { "type": "string", "description": "export_pdf=true 时的输出文件名（如 report.pdf）" }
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
        let full_page = args
            .get("full_page")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let export_pdf = args
            .get("export_pdf")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sid = ctx.session_id.to_string();
        let actuator = self.agent.browser_actuator();

        let (engine, tab_id) = match actuator
            .resolve_target_tab(&self.agent, req_tab, Some(&sid), true)
            .await
        {
            Ok(pair) => pair,
            Err(e) => return Ok(err_text(e, json!({}))),
        };

        if export_pdf {
            let dl_root = controlled_download_dir(
                Some(&self.agent.workspace()),
                &zhuye_config::paths::data_path_or_relative(&[]),
                Some(&sid),
            );
            let name = args
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("page.pdf");
            let dest = resolve_download_path(&dl_root, name);
            return match driver_emulation::export_pdf_file(engine.as_ref(), &tab_id, &dest).await {
                Ok(n) => Ok(ok_text(
                    format!("已导出 PDF ({n} bytes): {}", dest.display()),
                    json!({ "tab_id": tab_id.as_str(), "pdf_path": dest, "bytes": n }),
                )),
                Err(e) => Ok(err_text(e, json!({ "tab_id": tab_id.as_str() }))),
            };
        }

        let png =
            match driver_emulation::capture_screenshot_png_ext(engine.as_ref(), &tab_id, full_page)
                .await
            {
                Ok(b) => b,
                Err(e) => return Ok(err_text(e, json!({"tab_id": tab_id.as_str()}))),
            };
        let meta = driver::read_page_meta(engine.as_ref(), &tab_id).await.ok();
        let summary = format!(
            "Screenshot captured (full_page={full_page}) for tab {} ({})",
            tab_id,
            meta.as_ref().map_or("unknown", |m| m.url.as_str())
        );
        Ok(ToolOutput {
            content: vec![
                ContentBlock::text(summary),
                ContentBlock::Image {
                    data: png,
                    mime_type: "image/png".to_string(),
                },
            ],
            is_error: false,
            metadata: json!({"tab_id": tab_id.as_str(), "full_page": full_page}),
            elapsed_ms: 0,
        })
    }
}

/// 6. `browser_eval`：在隔离世界（支持可选 `frame_id` 跨域子帧）执行 JS 表达式（高危需审批）。
pub struct BrowserEvalTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserEvalTool {
    fn name(&self) -> &str {
        "browser_eval"
    }

    fn description(&self) -> &str {
        "在浏览器主文档或跨域 iframe 隔离世界中执行 JavaScript 表达式并返回值（高风险，受审批与 USER_TAKEOVER 约束）。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "expression": { "type": "string", "description": "JavaScript 表达式" },
                "frame_id": { "type": "string", "description": "可选跨域子帧 ID 或 URL 子串" },
                "tab_id": { "type": "string", "description": "可选标签页 ID" }
            },
            "required": ["expression"]
        })
    }

    fn required_permission(&self) -> PermissionMode {
        PermissionMode::Prompt
    }

    fn risk_level(&self, _args: &Value) -> RiskLevel {
        RiskLevel::High
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let expr = args
            .get("expression")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArgs {
                message: "缺少 expression 参数".into(),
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
        let session_id = match actuator
            .resolve_subframe_session(&tab_id, args.get("frame_id").and_then(Value::as_str))
            .await
        {
            Ok(s) => s,
            Err(e) => return Ok(err_text(e, json!({}))),
        };
        let tid_op = tab_id.clone();
        let expr_s = expr.to_string();
        let res = actuator
            .run_agent_op(
                &self.agent,
                &tab_id,
                &sid,
                "隔离世界脚本求值",
                None,
                move |engine| async move {
                    driver_debug::eval_in_session(
                        engine.as_ref(),
                        &tid_op,
                        session_id.as_deref(),
                        &expr_s,
                    )
                    .await
                },
            )
            .await;

        match res {
            Ok(val) => Ok(ok_text(
                serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string()),
                json!({"tab_id": tab_id.as_str()}),
            )),
            Err(e) => Ok(err_text(e, json!({"tab_id": tab_id.as_str()}))),
        }
    }
}
