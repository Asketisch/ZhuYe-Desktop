//! 第 13 个原生浏览器工具 `browser_playwright`：宿主机直控驱动 `@playwright/cli`。
//!
//! 补齐跨浏览器内核（Chromium / Firefox / WebKit）、`.trace` 时间旅行调试录制、
//! 60fps 带光标视频录制、`recording-start` 脚本生成、`run-code` 多步编排与 `storageState`；
//! 并支持通过 `attach_current_browser = true` 读取当前运行引擎的 `DevToolsActivePort`
//!（CEF 为 `$ZHUYE_HOME/cef-profile/DevToolsActivePort`，本机 Chrome 为 `$ZHUYE_HOME/browser-profile/DevToolsActivePort`）
//! 无缝附着到正在运行的 ZhuYe 内置浏览器，同时受 `[sandbox]` URL 策略与审批门约束。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::process::Command;
use zhuye_protocol::{PermissionMode, RiskLevel};
use zhuye_tools::{Tool, ToolContext, ToolError, ToolOutput};

use super::{err_text, ok_text};
use crate::browser_backend::devtools_inspect_url;
use crate::domain::browser::playwright_cli::{
    PLAYWRIGHT_DOWNLOAD_HOST_ENV, assess_playwright_args_risk, candidate_cli_bin_dirs,
    discover_playwright_cli_in, playwright_cli_runtime_root, validate_playwright_command_urls,
};
use crate::state::MinimalAgent;

const MAX_CLI_OUTPUT_CHARS: usize = 16_000;

/// 13. `browser_playwright`：调用官方 `playwright-cli` 覆盖 Trace/Video/Codegen/跨内核与 `run-code`。
pub struct BrowserPlaywrightTool {
    /// 宿主实例句柄。
    pub(in crate::browser_backend) agent: MinimalAgent,
}

#[async_trait]
impl Tool for BrowserPlaywrightTool {
    fn name(&self) -> &str {
        "browser_playwright"
    }

    fn description(&self) -> &str {
        "调用官方 playwright-cli 执行高阶 Playwright 能力：tracing-start/stop、video-start/stop、recording-start/stop、run-code、state-save/load、--browser=firefox/webkit，并可设 attach_current_browser=true 直接附着当前 ZhuYe 浏览器。"
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "args": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "传递给 playwright-cli 的参数数组，例如 [\"tracing-start\"]、[\"--browser=firefox\", \"open\", \"https://example.com\"]"
                },
                "attach_current_browser": {
                    "type": "boolean",
                    "default": false,
                    "description": "是否先读取当前 ZhuYe 浏览器的 DevToolsActivePort 并执行 attach --cdp 复用同页会话"
                },
                "session": {
                    "type": "string",
                    "description": "可选 Playwright CLI 持久会话名称（对应 -s=<name>）"
                }
            },
            "required": ["args"]
        })
    }

    fn action_permission(&self, args: &Value) -> PermissionMode {
        assess_playwright_args_risk(&extract_args(args)).0
    }

    fn risk_level(&self, args: &Value) -> RiskLevel {
        assess_playwright_args_risk(&extract_args(args)).1
    }

    async fn execute(&self, ctx: ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let cli_args = extract_args(&args);
        if cli_args.is_empty() {
            return Err(ToolError::InvalidArgs {
                message: "args 不能为空，请至少传入一个 playwright-cli 子命令".into(),
            });
        }
        let policy = self.agent.browser_actuator().policy().await;
        if let Err(e) = validate_playwright_command_urls(&cli_args, &policy) {
            return Ok(err_text(e, json!({ "policy": "denied" })));
        }

        let managed = playwright_cli_runtime_root();
        let search_dirs = candidate_cli_bin_dirs(&managed);
        let Some((cli_bin, source)) = discover_playwright_cli_in(&managed, &search_dirs) else {
            return Ok(err_text(
                "未检测到 playwright-cli：请前往「扩展中心 → 插件」点击一键安装 Playwright CLI，或运行 npm install -g @playwright/cli@latest",
                json!({ "installed": false }),
            ));
        };

        let ws = self.agent.workspace();
        let out_dir = if !ws.as_os_str().is_empty() {
            ws.join(".zhuye/playwright")
        } else {
            zhuye_config::paths::data_path_or_relative(&["playwright"])
        };
        let _ = std::fs::create_dir_all(&out_dir);
        let session = match args
            .get("session")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) => {
                if !is_safe_session_name(s) {
                    return Err(ToolError::InvalidArgs {
                        message: format!(
                            "非法 session 名称 '{s}'：仅允许字母/数字/点/下划线/连字符且不能以 '-' 开头"
                        ),
                    });
                }
                s.to_string()
            }
            None => {
                let raw = ctx.session_id.to_string();
                let short = raw.get(..8).unwrap_or(&raw);
                format!("zhuye-{short}")
            }
        };
        let attach_current = args
            .get("attach_current_browser")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let timeout_secs = if cli_args.iter().any(|a| a == "install-browser") {
            300
        } else {
            60
        };

        if attach_current {
            let Some(cdp_url) = devtools_inspect_url() else {
                return Ok(err_text(
                    "attach_current_browser=true 但当前 ZhuYe 浏览器尚未运行（缺少 DevToolsActivePort）",
                    json!({ "cdp": Value::Null }),
                ));
            };
            if let Err(e) = run_cli_once(
                &cli_bin,
                &ws,
                &out_dir,
                &search_dirs,
                &["-s", &session, "attach", &format!("--cdp={cdp_url}")],
                30,
            )
            .await
                && !e.to_ascii_lowercase().contains("already")
            {
                return Ok(err_text(
                    format!("附着当前 ZhuYe 浏览器失败 ({cdp_url}): {e}"),
                    json!({ "cdp": cdp_url }),
                ));
            }
        }

        let mut full_args = Vec::with_capacity(cli_args.len() + 2);
        let sub_is_global = cli_args.first().is_some_and(|s| {
            matches!(
                s.as_str(),
                "list"
                    | "install"
                    | "install-browser"
                    | "close-all"
                    | "kill-all"
                    | "show"
                    | "--help"
                    | "--version"
            )
        });
        if !sub_is_global
            && !cli_args
                .iter()
                .any(|a| a == "-s" || a.starts_with("--session"))
        {
            full_args.push(format!("-s={session}"));
        }
        // 若已附着当前浏览器并传入 `open <url>`，改走 `goto <url>`（无 url 则 `snapshot`）免再启第二个实例。
        if attach_current && cli_args.first().is_some_and(|s| s == "open") {
            if let Some(target_url) = cli_args.get(1).filter(|u| !u.starts_with('-')) {
                full_args.push("goto".to_string());
                full_args.push(target_url.clone());
            } else {
                full_args.push("snapshot".to_string());
            }
        } else {
            full_args.extend(cli_args);
        }

        let refs: Vec<&str> = full_args.iter().map(String::as_str).collect();
        match run_cli_once(&cli_bin, &ws, &out_dir, &search_dirs, &refs, timeout_secs).await {
            Ok(out) => Ok(ok_text(
                out,
                json!({
                    "session": session,
                    "source": source,
                    "output_dir": out_dir,
                    "attached": attach_current,
                }),
            )),
            Err(e) => Ok(err_text(e, json!({ "session": session }))),
        }
    }
}

fn is_safe_session_name(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 128
        && !raw.starts_with('-')
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn extract_args(args: &Value) -> Vec<String> {
    args.get("args")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

async fn run_cli_once(
    cli_bin: &Path,
    workspace: &Path,
    output_dir: &Path,
    path_dirs: &[PathBuf],
    args: &[&str],
    timeout_secs: u64,
) -> Result<String, String> {
    let mut cmd = Command::new(cli_bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.args(args)
        .env("PLAYWRIGHT_MCP_OUTPUT_DIR", output_dir)
        .env("NO_UPDATE_NOTIFIER", "1")
        .env("CI", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if !workspace.as_os_str().is_empty() && workspace.is_dir() {
        cmd.current_dir(workspace);
    }
    if let Ok(joined) = std::env::join_paths(path_dirs) {
        cmd.env("PATH", joined);
    }
    if let Ok(dl_host) = std::env::var(PLAYWRIGHT_DOWNLOAD_HOST_ENV)
        && !dl_host.trim().is_empty()
    {
        cmd.env(PLAYWRIGHT_DOWNLOAD_HOST_ENV, dl_host);
    }
    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| format!("playwright-cli 执行超时（超过 {timeout_secs}s）"))?
        .map_err(|e| format!("启动 playwright-cli 失败: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let mut combined = match (stdout.is_empty(), stderr.is_empty()) {
        (false, false) => format!("{stdout}\n{stderr}"),
        (false, true) => stdout,
        (true, false) => stderr,
        (true, true) => "(无标准输出)".to_string(),
    };
    if combined.chars().count() > MAX_CLI_OUTPUT_CHARS {
        let truncated: String = combined.chars().take(MAX_CLI_OUTPUT_CHARS).collect();
        combined = format!(
            "{truncated}\n\n... [输出已截断，完整归档在 {}]",
            output_dir.display()
        );
    }
    if !output.status.success() {
        return Err(format!("exit {:?}: {combined}", output.status.code()));
    }
    Ok(combined)
}
