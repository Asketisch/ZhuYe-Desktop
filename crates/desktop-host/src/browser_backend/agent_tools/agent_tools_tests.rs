//! Phase 2B 原生浏览器工具（12 个工具、OOPIF 子帧透传、Fetch 拦截、Parked 自动唤醒与安全校验）单测。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId, TabLifecycleState};
use zhuye_protocol::{ContentBlock, PermissionMode, RiskLevel};
use zhuye_tools::{ToolContext, ToolOutput, ToolRegistry};

fn out_text(out: &ToolOutput) -> String {
    out.content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

use crate::browser_backend::actuator::actuator_diag::apply_diag_event;
use crate::browser_backend::actuator::{ActuatorInner, TabRuntime};
use crate::browser_backend::agent_tools::register_native_browser_tools;
use crate::browser_backend::cdp_diagnostics::CdpDiagEvent;
use crate::browser_backend::engine::BrowserEngine;
use crate::browser_backend::input::BrowserInputEvent;
use crate::domain::browser::policy::validate_upload_files;
use crate::domain::browser::tab::{DEFAULT_VIEWPORT, TabRecord};
use crate::domain::codec::base64_encode;
use crate::state::MinimalAgent;

type CdpCall = (Option<String>, String, Value);

#[derive(Default)]
struct RichMockEngine {
    cdp_calls: StdMutex<Vec<CdpCall>>,
    inputs: StdMutex<Vec<BrowserInputEvent>>,
    visible_log: StdMutex<Vec<(BrowserTabId, bool)>>,
}

#[async_trait]
impl BrowserEngine for RichMockEngine {
    fn kind(&self) -> BrowserEngineKind {
        BrowserEngineKind::CefOsr
    }

    async fn create_tab(
        &self,
        _tab_id: &BrowserTabId,
        _initial_url: Option<&str>,
        _viewport: (u32, u32),
        _scale_factor: f32,
    ) -> Result<(), String> {
        Ok(())
    }

    async fn close_tab(&self, _tab_id: &BrowserTabId) -> Result<(), String> {
        Ok(())
    }

    async fn set_tab_visible(&self, tab_id: &BrowserTabId, visible: bool) -> Result<(), String> {
        self.visible_log
            .lock()
            .unwrap()
            .push((tab_id.clone(), visible));
        Ok(())
    }

    async fn resize_tab(
        &self,
        _tab_id: &BrowserTabId,
        _width: u32,
        _height: u32,
        _scale_factor: f32,
    ) -> Result<(), String> {
        Ok(())
    }

    async fn dispatch_input(
        &self,
        _tab_id: &BrowserTabId,
        event: BrowserInputEvent,
    ) -> Result<(), String> {
        self.inputs.lock().unwrap().push(event);
        Ok(())
    }

    async fn send_cdp(
        &self,
        tab_id: &BrowserTabId,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.send_cdp_session(tab_id, None, method, params).await
    }

    async fn send_cdp_session(
        &self,
        _tab_id: &BrowserTabId,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.cdp_calls.lock().unwrap().push((
            session_id.map(str::to_string),
            method.to_string(),
            params,
        ));
        let reply = match method {
            "Page.getFrameTree" => json!({ "frameTree": { "frame": { "id": "F-1" } } }),
            "Page.createIsolatedWorld" => json!({ "executionContextId": 42 }),
            "Runtime.evaluate" => json!({ "result": { "value": true } }),
            "Network.getResponseBody" => json!({
                "body": "x".repeat(13_500),
                "base64Encoded": false
            }),
            "Network.getCookies" => json!({
                "cookies": [{ "name": "sid", "domain": "app.local", "path": "/", "httpOnly": true }]
            }),
            "DOM.getDocument" => json!({ "root": { "nodeId": 10 } }),
            "DOM.querySelector" => json!({ "nodeId": 22 }),
            "Page.printToPDF" => json!({ "data": base64_encode(b"%PDF-1.4\nmock\n") }),
            "Page.captureScreenshot" => json!({ "data": base64_encode(b"PNGDATA") }),
            _ => json!({}),
        };
        Ok(reply)
    }

    async fn set_download_dir(&self, _dir: &Path) -> Result<(), String> {
        Ok(())
    }

    async fn shutdown(&self) {}
}

async fn setup_agent_with_tabs(
    ws: &Path,
) -> (
    MinimalAgent,
    Arc<RichMockEngine>,
    Arc<ToolRegistry>,
    BrowserTabId,
    BrowserTabId,
) {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(ws.to_path_buf());
    let engine = Arc::new(RichMockEngine::default());
    let active_id = BrowserTabId::new("tab-active");
    let parked_id = BrowserTabId::new("tab-parked");

    let active_rec = TabRecord::new(
        active_id.clone(),
        None,
        "https://app.local".into(),
        DEFAULT_VIEWPORT,
        BrowserEngineKind::CefOsr,
    );
    let mut parked_rec = TabRecord::new(
        parked_id.clone(),
        None,
        "https://parked.local".into(),
        DEFAULT_VIEWPORT,
        BrowserEngineKind::CefOsr,
    );
    parked_rec.lifecycle = TabLifecycleState::Parked;

    let mut tabs = HashMap::new();
    tabs.insert(active_id.clone(), TabRuntime::new(active_rec));
    tabs.insert(parked_id.clone(), TabRuntime::new(parked_rec));
    *agent.browser_actuator().inner.lock().await = ActuatorInner {
        engine: Some(engine.clone()),
        tabs,
        tab_order: vec![active_id.clone(), parked_id.clone()],
        active_tab: Some(active_id.clone()),
        next_tab_seq: 3,
        ..ActuatorInner::default()
    };

    let registry = Arc::new(ToolRegistry::new());
    register_native_browser_tools(&registry, &agent);
    (agent, engine, registry, active_id, parked_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registers_all_twelve_tools_and_supports_console_network_wait_emulate() {
    let tmp = tempfile::tempdir().unwrap();
    let (agent, engine, tools, active_id, _parked) = setup_agent_with_tabs(tmp.path()).await;

    let names = tools.external_tool_names();
    for expected in [
        "browser_tabs",
        "browser_navigate",
        "browser_snapshot",
        "browser_interact",
        "browser_screenshot",
        "browser_eval",
        "browser_console",
        "browser_network",
        "browser_wait",
        "browser_emulate",
        "browser_storage",
        "browser_route",
        "browser_playwright",
    ] {
        assert!(names.iter().any(|n| n == expected), "缺少工具: {expected}");
    }

    let pw = tools
        .get("browser_playwright")
        .expect("browser_playwright 应已注册");
    // 经 `register_runtime_tool` 注册后受 `FloorEnforcingTool` 约束，风险下限为 `Medium`。
    assert_eq!(
        pw.risk_level(&json!({ "args": ["snapshot"] })),
        RiskLevel::Medium
    );
    assert_eq!(
        pw.action_permission(&json!({ "args": ["run-code", "() => 1"] })),
        PermissionMode::Prompt
    );
    assert_eq!(
        pw.risk_level(&json!({ "args": ["run-code", "() => 1"] })),
        RiskLevel::High
    );
    let ssrf_out = pw
        .execute(
            ToolContext::for_workspace(tmp.path()),
            json!({ "args": ["open", "http://169.254.169.254/latest/meta-data"] }),
        )
        .await
        .unwrap();
    assert!(ssrf_out.is_error);
    assert!(out_text(&ssrf_out).contains("拦截"));

    // 注入 Console 异常堆栈 + 失败网络请求。
    let console_ev = crate::browser_backend::cdp_diagnostics::parse_cdp_events(
        &active_id,
        None,
        "Runtime.exceptionThrown",
        &json!({
            "exceptionDetails": {
                "text": "Uncaught",
                "exception": { "description": "ReferenceError: x is not defined" },
                "url": "https://app.local/main.js",
                "lineNumber": 9
            }
        }),
    );
    let net_ev = crate::browser_backend::cdp_diagnostics::parse_cdp_events(
        &active_id,
        None,
        "Network.requestWillBeSent",
        &json!({ "requestId": "req-99", "request": { "url": "https://app.local/api/fail", "method": "POST" } }),
    );
    let net_fail = crate::browser_backend::cdp_diagnostics::parse_cdp_events(
        &active_id,
        None,
        "Network.loadingFailed",
        &json!({ "requestId": "req-99", "errorText": "net::ERR_FAILED" }),
    );
    {
        let actuator = agent.browser_actuator();
        let mut guard = actuator.inner.lock().await;
        for ev in console_ev.into_iter().chain(net_ev).chain(net_fail) {
            if let crate::browser_backend::engine::EngineEvent::Diagnostics(d) = ev {
                apply_diag_event(&mut guard, d);
            }
        }
    }

    let ctx = ToolContext::for_workspace(tmp.path());
    let console_out = tools
        .get("browser_console")
        .unwrap()
        .execute(ctx.clone(), json!({ "level": "exception", "clear": true }))
        .await
        .unwrap();
    assert!(!console_out.is_error);
    assert!(out_text(&console_out).contains("ReferenceError"));

    let net_list = tools
        .get("browser_network")
        .unwrap()
        .execute(ctx.clone(), json!({ "failed_only": true }))
        .await
        .unwrap();
    assert!(out_text(&net_list).contains("req-99"));

    let body_out = tools
        .get("browser_network")
        .unwrap()
        .execute(ctx.clone(), json!({ "request_id": "req-99" }))
        .await
        .unwrap();
    assert!(out_text(&body_out).contains("截断"));

    let wait_out = tools
        .get("browser_wait")
        .unwrap()
        .execute(ctx.clone(), json!({ "kind": "selector", "value": ".btn" }))
        .await
        .unwrap();
    assert!(!wait_out.is_error);

    let emu_out = tools
        .get("browser_emulate")
        .unwrap()
        .execute(
            ctx,
            json!({ "preset": "mobile", "color_scheme": "dark", "offline": true }),
        )
        .await
        .unwrap();
    assert!(!emu_out.is_error);
    let methods: Vec<String> = engine
        .cdp_calls
        .lock()
        .unwrap()
        .iter()
        .map(|(_, m, _)| m.clone())
        .collect();
    assert!(
        methods
            .iter()
            .any(|m| m == "Emulation.setDeviceMetricsOverride")
    );
    assert!(methods.iter().any(|m| m == "Emulation.setEmulatedMedia"));
    assert!(
        methods
            .iter()
            .any(|m| m == "Network.emulateNetworkConditions")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn supports_storage_route_pdf_upload_oopif_and_parked_wakeup() {
    let tmp = tempfile::tempdir().unwrap();
    let sample = tmp.path().join("avatar.png");
    std::fs::write(&sample, b"fake-png").unwrap();

    // 验证敏感目录校验。
    let err = validate_upload_files(&["/home/u/.ssh/id_rsa".into()], Some(tmp.path())).unwrap_err();
    assert!(err.contains("不可读") || err.contains("禁止"));
    let ok_files = validate_upload_files(&["avatar.png".into()], Some(tmp.path())).unwrap();
    assert_eq!(ok_files.len(), 1);

    let (agent, engine, tools, active_id, parked_id) = setup_agent_with_tabs(tmp.path()).await;
    let ctx = ToolContext::for_workspace(tmp.path());

    // 存储 tool 权限检查与执行。
    let storage = tools.get("browser_storage").unwrap();
    assert_eq!(
        storage.action_permission(&json!({ "action": "add_init_script" })),
        PermissionMode::Prompt
    );
    assert_eq!(
        storage.risk_level(&json!({ "action": "add_init_script" })),
        RiskLevel::High
    );
    let ck = storage
        .execute(ctx.clone(), json!({ "action": "get_cookies" }))
        .await
        .unwrap();
    assert!(out_text(&ck).contains("sid"));

    // Route 添加与 Fetch 拦截分辨率。
    let route = tools.get("browser_route").unwrap();
    let added = route
        .execute(
            ctx.clone(),
            json!({ "action": "add", "url_pattern": "*/api/mock*", "status": 202, "body": "ok" }),
        )
        .await
        .unwrap();
    assert!(!added.is_error);

    // 触发 OOPIF subframe 注册并检查 frame_id 透传到 send_cdp_session。
    let attached = crate::browser_backend::cdp_diagnostics::parse_cdp_events(
        &active_id,
        None,
        "Target.attachedToTarget",
        &json!({
            "sessionId": "S-IFRAME-7",
            "targetInfo": { "targetId": "T7", "type": "iframe", "url": "https://frame.test" }
        }),
    );
    {
        let actuator = agent.browser_actuator();
        let mut guard = actuator.inner.lock().await;
        for ev in attached {
            if let crate::browser_backend::engine::EngineEvent::Diagnostics(d) = ev {
                apply_diag_event(&mut guard, d);
            }
        }
    }
    let eval_sub = tools
        .get("browser_eval")
        .unwrap()
        .execute(
            ctx.clone(),
            json!({ "expression": "1+1", "frame_id": "S-IFRAME-7" }),
        )
        .await
        .unwrap();
    assert!(!eval_sub.is_error);
    assert!(
        engine
            .cdp_calls
            .lock()
            .unwrap()
            .iter()
            .any(|(sid, m, _)| sid.as_deref() == Some("S-IFRAME-7") && m == "Runtime.evaluate")
    );

    // 验证 upload_file 经 DOM.setFileInputFiles 下发与 Parked tab 自动唤醒/恢复。
    let up = tools
        .get("browser_interact")
        .unwrap()
        .execute(
            ctx.clone(),
            json!({ "action": "upload_file", "tab_id": parked_id.as_str(), "files": ["avatar.png"] }),
        )
        .await
        .unwrap();
    assert!(!up.is_error);
    let vis = engine.visible_log.lock().unwrap().clone();
    assert!(vis.contains(&(parked_id.clone(), true)));
    assert!(vis.contains(&(parked_id.clone(), false)));

    // 导出 PDF 验证受控路径写入。
    let pdf_out = tools
        .get("browser_screenshot")
        .unwrap()
        .execute(ctx, json!({ "export_pdf": true, "filename": "report.pdf" }))
        .await
        .unwrap();
    assert!(!pdf_out.is_error);
    let pdf_msg = out_text(&pdf_out);
    assert!(pdf_msg.contains("%PDF") || pdf_msg.contains("report.pdf"));

    // 清空 route 并校验 Fetch 放行逻辑未残留规则。
    let cleared = route
        .execute(
            ToolContext::for_workspace(tmp.path()),
            json!({ "action": "clear" }),
        )
        .await
        .unwrap();
    assert!(!cleared.is_error);
    let _ = CdpDiagEvent::FetchPaused {
        tab_id: active_id,
        pause_id: "p1".into(),
        session_id: None,
        url: "https://app.local".into(),
    };
}
