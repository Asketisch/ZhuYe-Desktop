//! `BrowserActuator`、模拟引擎多标签页生命周期、租约抢占、`USER_TAKEOVER` 中止与原生工具风险策略单测。

use std::any::Any;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId, LeaseStateDto, TabLifecycleState};
use zhuye_protocol::{PermissionMode, RiskLevel};

use crate::browser_backend::actuator::{ActuatorInner, BrowserActuator, TabRuntime};
use crate::browser_backend::agent_tools::register_native_browser_tools;
use crate::browser_backend::engine::BrowserEngine;
use crate::browser_backend::input::BrowserInputEvent;
use crate::domain::browser::BrowserWorkbenchSnapshot;
use crate::domain::browser::frame::BrowserFramePayload;
use crate::domain::browser::tab::{DEFAULT_VIEWPORT, TabRecord};
use crate::runtime::{BoxFuture, HostPlatformSink};
use crate::state::MinimalAgent;

#[derive(Default)]
struct RecordingSink {
    states: StdMutex<Vec<BrowserWorkbenchSnapshot>>,
    frames_v2: StdMutex<Vec<BrowserTabId>>,
}

impl HostPlatformSink for RecordingSink {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn emit_agent_event(&self, _event: zhuye_protocol::Event) {}

    fn emit_browser_frame(&self, _base64_jpeg: &str) {}

    fn prefers_binary_browser_frames(&self) -> bool {
        true
    }

    fn emit_browser_frame_v2(&self, frame: BrowserFramePayload) {
        let tid = match frame {
            BrowserFramePayload::EncodedJpeg { tab_id, .. }
            | BrowserFramePayload::RawBgra { tab_id, .. } => tab_id,
            #[cfg(target_os = "macos")]
            BrowserFramePayload::MacIoSurface { tab_id, .. } => tab_id,
        };
        self.frames_v2.lock().unwrap().push(tid);
    }

    fn emit_browser_state(&self, snapshot: BrowserWorkbenchSnapshot) {
        self.states.lock().unwrap().push(snapshot);
    }

    fn spawn_task(&self, fut: BoxFuture) {
        tokio::spawn(fut);
    }
}

struct MockEngine {
    visible_log: StdMutex<Vec<(BrowserTabId, bool)>>,
    cdp_calls: StdMutex<Vec<(String, Value)>>,
    eval_delay_ms: u64,
}

#[async_trait]
impl BrowserEngine for MockEngine {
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
        _event: BrowserInputEvent,
    ) -> Result<(), String> {
        Ok(())
    }

    async fn send_cdp(
        &self,
        _tab_id: &BrowserTabId,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.cdp_calls
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
        if self.eval_delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.eval_delay_ms)).await;
        }
        if method == "Runtime.evaluate" {
            if params
                .get("expression")
                .and_then(Value::as_str)
                .is_some_and(|e| e.contains("document.readyState"))
            {
                return Ok(json!({"result": {"value": "complete"}}));
            }
            return Ok(json!({"result": {"value": "ok"}}));
        }
        Ok(json!({}))
    }

    async fn set_download_dir(&self, _dir: &Path) -> Result<(), String> {
        Ok(())
    }

    async fn shutdown(&self) {}
}

fn seed_actuator_with_engine(
    agent: &MinimalAgent,
    sink: Arc<RecordingSink>,
    eval_delay_ms: u64,
) -> (BrowserActuator, Arc<MockEngine>, BrowserTabId) {
    agent.set_platform_sink(sink);
    let actuator = BrowserActuator::new();
    let engine = Arc::new(MockEngine {
        visible_log: StdMutex::new(Vec::new()),
        cdp_calls: StdMutex::new(Vec::new()),
        eval_delay_ms,
    });
    let tid = BrowserTabId::new("tab-1");
    let rec = TabRecord::new(
        tid.clone(),
        Some("sess-a".into()),
        "https://seed.test".into(),
        DEFAULT_VIEWPORT,
        BrowserEngineKind::CefOsr,
    );
    let mut tabs = HashMap::new();
    tabs.insert(tid.clone(), TabRuntime::new(rec));
    let rt = ActuatorInner {
        engine: Some(engine.clone()),
        tabs,
        tab_order: vec![tid.clone()],
        active_tab: Some(tid.clone()),
        next_tab_seq: 2,
        ..ActuatorInner::default()
    };
    *actuator.inner.blocking_lock() = rt;
    (actuator, engine, tid)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tabs_park_activate_and_close_roundtrip() {
    let agent = MinimalAgent::new_empty();
    let sink = Arc::new(RecordingSink::default());
    let agent_c = agent.clone();
    let sink_c = sink.clone();
    let (actuator, engine, tab1) =
        tokio::task::spawn_blocking(move || seed_actuator_with_engine(&agent_c, sink_c, 0))
            .await
            .unwrap();

    let tab2 = actuator
        .open_tab(&agent, Some("sess-b".into()), Some("https://two.test"))
        .await
        .unwrap();
    assert_eq!(tab2.lifecycle, TabLifecycleState::Active);

    let snap = actuator.snapshot().await;
    assert_eq!(snap.tabs.len(), 2);
    assert_eq!(snap.tabs[0].lifecycle, TabLifecycleState::Parked);
    assert_eq!(snap.active_tab_id, Some(tab2.tab_id.clone()));

    let snap = actuator.activate_tab(&agent, &tab1).await.unwrap();
    assert_eq!(snap.active_tab_id, Some(tab1.clone()));
    assert_eq!(snap.tabs[0].lifecycle, TabLifecycleState::Active);
    assert_eq!(snap.tabs[1].lifecycle, TabLifecycleState::Parked);

    let snap = actuator.park_tab(&agent, Some(&tab1)).await.unwrap();
    assert!(
        snap.tabs
            .iter()
            .all(|t| t.lifecycle == TabLifecycleState::Parked)
    );

    let snap = actuator.close_tab(&agent, &tab1).await.unwrap();
    assert_eq!(snap.tabs.len(), 1);
    assert_eq!(snap.active_tab_id, Some(tab2.tab_id));
    assert!(!engine.visible_log.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn user_takeover_aborts_inflight_agent_op_and_blocks_until_released() {
    let agent = MinimalAgent::new_empty();
    let sink = Arc::new(RecordingSink::default());
    let agent_c = agent.clone();
    let sink_c = sink.clone();
    let (actuator, _engine, tab1) =
        tokio::task::spawn_blocking(move || seed_actuator_with_engine(&agent_c, sink_c, 2_000))
            .await
            .unwrap();

    let act_op = actuator.clone();
    let agent_op = agent.clone();
    let tid_op = tab1.clone();
    let handle = tokio::spawn(async move {
        act_op
            .run_agent_op(
                &agent_op,
                &tid_op,
                "sess-a",
                "慢速脚本",
                None,
                |eng| async move {
                    eng.send_cdp(&BrowserTabId::new("tab-1"), "Runtime.evaluate", json!({}))
                        .await
                },
            )
            .await
    });

    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    let snap = actuator
        .take_over_tab(&agent, Some(&tab1), Some("用户手动登录".into()))
        .await
        .unwrap();
    assert!(matches!(
        snap.tabs[0].lease,
        LeaseStateDto::UserTakeover { .. }
    ));

    let err = handle.await.unwrap().unwrap_err();
    assert!(err.contains("USER_TAKEOVER"));

    // 接管未解除前禁止后续 Agent 操作。
    let err2 = actuator
        .run_agent_op(&agent, &tab1, "sess-a", "click", None, |_| async { Ok(()) })
        .await
        .unwrap_err();
    assert!(err2.contains("USER_TAKEOVER"));

    // 交还控制权后恢复可执行。
    let snap = actuator
        .release_takeover(&agent, Some(&tab1))
        .await
        .unwrap();
    assert_eq!(snap.tabs[0].lease, LeaseStateDto::Idle);
    let ok = actuator
        .run_agent_op(&agent, &tab1, "sess-a", "click", None, |_| async { Ok(42) })
        .await
        .unwrap();
    assert_eq!(ok, 42);
}

#[test]
fn native_browser_tools_register_and_enforce_high_risk_eval() {
    let agent = MinimalAgent::new_empty();
    let tools = Arc::new(zhuye_tools::ToolRegistry::new());
    register_native_browser_tools(&tools, &agent);
    let names = tools.external_tool_names();
    for expected in [
        "browser_tabs",
        "browser_navigate",
        "browser_snapshot",
        "browser_interact",
        "browser_screenshot",
        "browser_eval",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "缺少原生工具: {expected}"
        );
    }

    let eval_tool = tools.get("browser_eval").expect("browser_eval 应已注册");
    assert_eq!(eval_tool.required_permission(), PermissionMode::Prompt);
    assert_eq!(
        eval_tool.risk_level(&json!({"expression": "1+1"})),
        RiskLevel::High
    );

    let nav = tools
        .get("browser_navigate")
        .expect("browser_navigate 应已注册");
    assert_eq!(
        nav.risk_level(&json!({"url": "https://github.com/login"})),
        RiskLevel::High
    );
}

struct ActiveProfileResetGuard(std::path::PathBuf);

impl Drop for ActiveProfileResetGuard {
    fn drop(&mut self) {
        crate::browser_backend::clear_active_profile_if(&self.0);
    }
}

#[test]
fn cef_profile_is_isolated_from_chrome_and_devtools_routes_by_active_engine() {
    let cef_default = crate::browser_backend::cef_profile_dir();
    let chrome_default = crate::browser_backend::chrome::profile_dir();
    assert_ne!(cef_default, chrome_default);
    assert_eq!(
        cef_default.file_name().and_then(|n| n.to_str()),
        Some("cef-profile")
    );
    assert_eq!(
        chrome_default.file_name().and_then(|n| n.to_str()),
        Some("browser-profile")
    );

    let cef_tmp = tempfile::tempdir().unwrap();
    let chrome_tmp = tempfile::tempdir().unwrap();

    // 写入旧端口后验证 write_devtools_active_port 会覆盖陈旧端口，避免沿用失效端口。
    crate::browser_backend::write_devtools_active_port(cef_tmp.path(), 11111, None);
    crate::browser_backend::write_devtools_active_port(
        cef_tmp.path(),
        62472,
        Some("/devtools/browser"),
    );
    crate::browser_backend::write_devtools_active_port(chrome_tmp.path(), 62442, None);

    let _reset = ActiveProfileResetGuard(cef_tmp.path().to_path_buf());
    crate::browser_backend::set_active_profile_dir(Some(cef_tmp.path().to_path_buf()));
    assert_eq!(
        crate::browser_backend::devtools_inspect_url().as_deref(),
        Some("http://127.0.0.1:62472")
    );
    assert_eq!(
        crate::browser_backend::profile_dir(),
        cef_tmp.path().to_path_buf()
    );

    // 清理非匹配路径不会误清正在运行的 CEF 活动状态。
    crate::browser_backend::clear_active_profile_if(chrome_tmp.path());
    assert_eq!(
        crate::browser_backend::devtools_inspect_url().as_deref(),
        Some("http://127.0.0.1:62472")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn navigate_normalizes_bare_domain_bing_com_before_policy_and_driver() {
    let agent = MinimalAgent::new_empty();
    let sink = Arc::new(RecordingSink::default());
    agent.set_platform_sink(sink);
    let engine = Arc::new(MockEngine {
        visible_log: StdMutex::new(Vec::new()),
        cdp_calls: StdMutex::new(Vec::new()),
        eval_delay_ms: 0,
    });
    let tid = BrowserTabId::new("tab-1");
    let mut tabs = HashMap::new();
    tabs.insert(
        tid.clone(),
        TabRuntime::new(TabRecord::new(
            tid.clone(),
            Some("sess-a".into()),
            "https://seed.test".into(),
            DEFAULT_VIEWPORT,
            BrowserEngineKind::CefOsr,
        )),
    );
    *agent.browser_actuator().inner.lock().await = ActuatorInner {
        engine: Some(engine.clone()),
        tabs,
        tab_order: vec![tid.clone()],
        active_tab: Some(tid),
        next_tab_seq: 2,
        ..ActuatorInner::default()
    };

    let status = crate::browser_backend::navigate(&agent, "bing.com")
        .await
        .expect("裸域名 bing.com 应先补齐 https:// 后通过策略校验并完成导航");
    assert!(status.running);
    {
        let calls = engine.cdp_calls.lock().unwrap();
        let nav_call = calls
            .iter()
            .find(|(m, _)| m == "Page.navigate")
            .expect("应发出 Page.navigate CDP 指令");
        assert_eq!(
            nav_call.1.get("url").and_then(Value::as_str),
            Some("https://bing.com")
        );
    }

    let denied = crate::browser_backend::navigate(&agent, "javascript:alert(1)").await;
    assert!(denied.is_err(), "危险协议即使经过归一化也必须被策略拦截");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn navigate_emits_loading_state_immediately_and_syncs_after_completion() {
    let agent = MinimalAgent::new_empty();
    let sink = Arc::new(RecordingSink::default());
    agent.set_platform_sink(sink.clone());
    let engine = Arc::new(MockEngine {
        visible_log: StdMutex::new(Vec::new()),
        cdp_calls: StdMutex::new(Vec::new()),
        eval_delay_ms: 0,
    });
    let tid = BrowserTabId::new("tab-1");
    let mut tabs = HashMap::new();
    tabs.insert(
        tid.clone(),
        TabRuntime::new(TabRecord::new(
            tid.clone(),
            Some("sess-a".into()),
            "about:blank".into(),
            DEFAULT_VIEWPORT,
            BrowserEngineKind::CefOsr,
        )),
    );
    *agent.browser_actuator().inner.lock().await = ActuatorInner {
        engine: Some(engine),
        tabs,
        tab_order: vec![tid],
        active_tab: Some(BrowserTabId::new("tab-1")),
        next_tab_seq: 2,
        ..ActuatorInner::default()
    };

    let _ = crate::browser_backend::navigate(&agent, "bing.com")
        .await
        .unwrap();
    let states = sink.states.lock().unwrap();
    assert!(
        states.iter().any(|s| s
            .tabs
            .iter()
            .any(|t| t.loading && t.url == "https://bing.com")),
        "navigate 开始时应先推送 loading=true 且带归一化 URL 的快照"
    );
    assert!(
        states
            .last()
            .is_some_and(|s| s.tabs.iter().all(|t| !t.loading)),
        "navigate 结束后应将 loading 复位为 false"
    );
}
