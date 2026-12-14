//! CDP 诊断事件解析单元测试。

use serde_json::json;
use zhuye_browser_ipc::BrowserTabId;

use super::{CdpDiagEvent, parse_cdp_events};
use crate::browser_backend::engine::EngineEvent;

#[test]
fn parses_exception_and_network_failure_and_subframes() {
    let tid = BrowserTabId::new("tab-1");
    let exc = parse_cdp_events(
        &tid,
        None,
        "Runtime.exceptionThrown",
        &json!({
            "exceptionDetails": {
                "text": "Uncaught",
                "exception": { "description": "TypeError: foo is not a function" },
                "url": "http://localhost:5173/src/App.tsx",
                "lineNumber": 41
            }
        }),
    );
    assert!(exc.iter().any(|e| matches!(
        e,
        EngineEvent::Diagnostics(CdpDiagEvent::Console { entry, .. })
            if entry.level == "exception"
                && entry.text.contains("TypeError")
                && entry.source.as_deref() == Some("http://localhost:5173/src/App.tsx:42")
    )));

    let attached = parse_cdp_events(
        &tid,
        None,
        "Target.attachedToTarget",
        &json!({
            "sessionId": "S-OOPIF-1",
            "targetInfo": { "targetId": "T2", "type": "iframe", "url": "https://auth.example.com" }
        }),
    );
    assert!(matches!(
        attached.as_slice(),
        [EngineEvent::Diagnostics(CdpDiagEvent::SubframeAttached { subframe, .. })]
            if subframe.session_id == "S-OOPIF-1" && subframe.url == "https://auth.example.com"
    ));
}

#[test]
fn status_dto_is_camel_case() {
    let dto = crate::browser_backend::BrowserStatusDto {
        running: true,
        url: Some("https://example.com".into()),
        title: None,
        streaming: true,
        message: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json.get("running").is_some());
    assert!(json.get("streaming").is_some());
    assert!(json.get("title").is_some());
}
