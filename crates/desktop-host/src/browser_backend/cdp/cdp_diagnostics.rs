//! 统一 CDP 诊断事件解析、Console/Network 环形缓冲模型、OOPIF 子帧索引与 Fetch 拦截路由引擎。

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zhuye_browser_ipc::BrowserTabId;

pub use super::cdp_route::{RouteRule, build_fetch_resolution, match_route_rule};
use crate::browser_backend::engine::EngineEvent;

/// 控制台日志条目（包含普通输出、警告与未捕获 JS/TS 异常堆栈）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleEntry {
    /// 采集时间戳（毫秒）。
    pub timestamp_ms: u64,
    /// 日志级别（`log` / `info` / `warning` / `error` / `exception`）。
    pub level: String,
    /// 格式化消息正文。
    pub text: String,
    /// 可选源码位置或帧来源。
    pub source: Option<String>,
}

/// 网络请求生命周期追踪条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEntry {
    /// CDP `requestId`（可用于调 `Network.getResponseBody` 拉取响应体）。
    pub request_id: String,
    /// 请求 URL。
    pub url: String,
    /// HTTP 方法。
    pub method: String,
    /// 资源类型（`XHR` / `Fetch` / `Document` / `Script` 等）。
    pub resource_type: String,
    /// HTTP 状态码（尚未收到响应时为 `None`）。
    pub status: Option<i64>,
    /// 状态描述。
    pub status_text: String,
    /// MIME 类型。
    pub mime_type: Option<String>,
    /// 是否发生网络层错误（如 CORS / `ERR_CONNECTION_REFUSED`）。
    pub failed: bool,
    /// 失败错误描述。
    pub error_text: Option<String>,
    /// 发起时间戳（毫秒）。
    pub started_at_ms: u64,
    /// 完成/失败时间戳（毫秒）。
    pub finished_at_ms: Option<u64>,
}

/// 标签页内已自动附着的跨域 `iframe`（OOPIF）扁平会话信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubframeTarget {
    /// CDP 扁平 `sessionId`。
    pub session_id: String,
    /// 目标 `targetId`。
    pub target_id: String,
    /// 子帧 URL。
    pub url: String,
    /// 目标类型（通常为 `iframe`）。
    pub target_type: String,
}

/// 统一细分诊断与拦截事件（附加到 [`EngineEvent::Diagnostics`]）。
#[derive(Debug, Clone)]
pub enum CdpDiagEvent {
    /// 控制台日志或未捕获异常。
    Console {
        tab_id: BrowserTabId,
        entry: ConsoleEntry,
    },
    /// 新网络请求发起。
    NetworkStarted {
        tab_id: BrowserTabId,
        entry: NetworkEntry,
    },
    /// 收到网络响应头与状态码。
    NetworkResponse {
        tab_id: BrowserTabId,
        request_id: String,
        status: i64,
        status_text: String,
        mime_type: Option<String>,
    },
    /// 网络请求完成。
    NetworkFinished {
        tab_id: BrowserTabId,
        request_id: String,
    },
    /// 网络请求失败（如超时、DNS 或 CORS 阻断）。
    NetworkFailed {
        tab_id: BrowserTabId,
        request_id: String,
        error_text: String,
    },
    /// 跨域子帧（OOPIF）已附着扁平会话。
    SubframeAttached {
        tab_id: BrowserTabId,
        subframe: SubframeTarget,
    },
    /// 子帧会话已分离。
    SubframeDetached {
        tab_id: BrowserTabId,
        session_id: String,
    },
    /// `Fetch.requestPaused` 待裁决请求。
    FetchPaused {
        tab_id: BrowserTabId,
        pause_id: String,
        session_id: Option<String>,
        url: String,
    },
    /// 页面触发 `window.open` 新窗请求（OSR 下已安全拦截转为通知）。
    PopupRequested { tab_id: BrowserTabId, url: String },
}

/// 将任意引擎透传的 CDP 异步事件统一解析为宿主机 [`EngineEvent`] 列表（消除 CEF/Chrome 重复逻辑）。
pub fn parse_cdp_events(
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    method: &str,
    params: &Value,
) -> Vec<EngineEvent> {
    let mut out = Vec::new();
    let now = now_epoch_ms();
    match method {
        "Page.frameNavigated" => {
            if session_id.is_none()
                && params.pointer("/frame/parentId").is_none()
                && let Some(url) = params
                    .pointer("/frame/url")
                    .and_then(Value::as_str)
                    .filter(|u| !u.is_empty())
            {
                out.push(EngineEvent::TabStateChanged {
                    tab_id: tab_id.clone(),
                    url: Some(url.to_string()),
                    title: None,
                    can_go_back: None,
                    can_go_forward: None,
                    loading: None,
                });
            }
        }
        "Page.frameStartedLoading" if session_id.is_none() => {
            out.push(EngineEvent::TabStateChanged {
                tab_id: tab_id.clone(),
                url: None,
                title: None,
                can_go_back: None,
                can_go_forward: None,
                loading: Some(true),
            });
        }
        "Page.loadEventFired" if session_id.is_none() => {
            out.push(EngineEvent::TabStateChanged {
                tab_id: tab_id.clone(),
                url: None,
                title: None,
                can_go_back: None,
                can_go_forward: None,
                loading: Some(false),
            });
        }
        "Runtime.consoleAPICalled" => {
            let level = params
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("log")
                .to_string();
            let text = params
                .get("args")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| {
                            a.get("value")
                                .map(|v| match v {
                                    Value::String(s) => s.clone(),
                                    Value::Null => "null".to_string(),
                                    other => other.to_string(),
                                })
                                .or_else(|| {
                                    a.get("description")
                                        .and_then(Value::as_str)
                                        .map(str::to_string)
                                })
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            if !text.is_empty() {
                let source = extract_top_frame(params.get("stackTrace"));
                out.push(EngineEvent::ConsoleLog {
                    tab_id: tab_id.clone(),
                    level: level.clone(),
                    text: text.clone(),
                });
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::Console {
                    tab_id: tab_id.clone(),
                    entry: ConsoleEntry {
                        timestamp_ms: now,
                        level,
                        text,
                        source,
                    },
                }));
            }
        }
        "Runtime.exceptionThrown" => {
            let details = params.get("exceptionDetails").unwrap_or(&Value::Null);
            let msg = details
                .pointer("/exception/description")
                .or_else(|| details.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("Uncaught exception")
                .to_string();
            let source = extract_top_frame(details.get("stackTrace")).or_else(|| {
                details.get("url").and_then(Value::as_str).map(|u| {
                    format!(
                        "{u}:{}",
                        details
                            .get("lineNumber")
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                            + 1
                    )
                })
            });
            out.push(EngineEvent::ConsoleLog {
                tab_id: tab_id.clone(),
                level: "exception".into(),
                text: msg.clone(),
            });
            out.push(EngineEvent::Diagnostics(CdpDiagEvent::Console {
                tab_id: tab_id.clone(),
                entry: ConsoleEntry {
                    timestamp_ms: now,
                    level: "exception".into(),
                    text: msg,
                    source,
                },
            }));
        }
        "Network.requestWillBeSent" => {
            let req_id = params
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let url = params
                .pointer("/request/url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !req_id.is_empty() && !url.starts_with("data:") {
                let method_s = params
                    .pointer("/request/method")
                    .and_then(Value::as_str)
                    .unwrap_or("GET")
                    .to_string();
                let rtype = params
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("Other")
                    .to_string();
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::NetworkStarted {
                    tab_id: tab_id.clone(),
                    entry: NetworkEntry {
                        request_id: req_id,
                        url,
                        method: method_s,
                        resource_type: rtype,
                        status: None,
                        status_text: String::new(),
                        mime_type: None,
                        failed: false,
                        error_text: None,
                        started_at_ms: now,
                        finished_at_ms: None,
                    },
                }));
            }
        }
        "Network.responseReceived" => {
            let req_id = params
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let status = params
                .pointer("/response/status")
                .and_then(Value::as_i64)
                .unwrap_or(200);
            let status_text = params
                .pointer("/response/statusText")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mime = params
                .pointer("/response/mimeType")
                .and_then(Value::as_str)
                .map(str::to_string);
            let url = params
                .pointer("/response/url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !req_id.is_empty() {
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::NetworkResponse {
                    tab_id: tab_id.clone(),
                    request_id: req_id,
                    status,
                    status_text: status_text.clone(),
                    mime_type: mime,
                }));
            }
            if status >= 400 {
                out.push(EngineEvent::NetworkError {
                    tab_id: tab_id.clone(),
                    url,
                    status,
                    detail: status_text,
                });
            }
        }
        "Network.loadingFinished" => {
            if let Some(req_id) = params.get("requestId").and_then(Value::as_str) {
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::NetworkFinished {
                    tab_id: tab_id.clone(),
                    request_id: req_id.to_string(),
                }));
            }
        }
        "Network.loadingFailed" => {
            let req_id = params
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let err_s = params
                .get("errorText")
                .and_then(Value::as_str)
                .unwrap_or("net::ERR_FAILED")
                .to_string();
            if !req_id.is_empty() {
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::NetworkFailed {
                    tab_id: tab_id.clone(),
                    request_id: req_id,
                    error_text: err_s.clone(),
                }));
            }
            out.push(EngineEvent::NetworkError {
                tab_id: tab_id.clone(),
                url: String::new(),
                status: 0,
                detail: err_s,
            });
        }
        "Target.attachedToTarget" => {
            if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                let info = params.get("targetInfo").unwrap_or(&Value::Null);
                let target_id = info
                    .get("targetId")
                    .and_then(Value::as_str)
                    .unwrap_or(sid)
                    .to_string();
                let url = info
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let target_type = info
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("iframe")
                    .to_string();
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::SubframeAttached {
                    tab_id: tab_id.clone(),
                    subframe: SubframeTarget {
                        session_id: sid.to_string(),
                        target_id,
                        url,
                        target_type,
                    },
                }));
            }
        }
        "Target.detachedFromTarget" => {
            if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::SubframeDetached {
                    tab_id: tab_id.clone(),
                    session_id: sid.to_string(),
                }));
            }
        }
        "Target.targetCreated" => {
            if params.pointer("/targetInfo/type").and_then(Value::as_str) == Some("popup_request")
                && let Some(url) = params.pointer("/targetInfo/url").and_then(Value::as_str)
            {
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::PopupRequested {
                    tab_id: tab_id.clone(),
                    url: url.to_string(),
                }));
            }
        }
        "Fetch.requestPaused" => {
            if let Some(pause_id) = params.get("requestId").and_then(Value::as_str) {
                let url = params
                    .pointer("/request/url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                out.push(EngineEvent::Diagnostics(CdpDiagEvent::FetchPaused {
                    tab_id: tab_id.clone(),
                    pause_id: pause_id.to_string(),
                    session_id: session_id.map(str::to_string),
                    url,
                }));
            }
        }
        "Page.javascriptDialogOpening" => {
            let kind = params
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("alert");
            let msg = params.get("message").and_then(Value::as_str).unwrap_or("");
            out.push(EngineEvent::Diagnostics(CdpDiagEvent::Console {
                tab_id: tab_id.clone(),
                entry: ConsoleEntry {
                    timestamp_ms: now,
                    level: "info".into(),
                    text: format!("[JS Dialog:{kind}] {msg}"),
                    source: params
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                },
            }));
        }
        _ => {}
    }
    out
}

fn extract_top_frame(stack: Option<&Value>) -> Option<String> {
    let frame = stack?.get("callFrames")?.as_array()?.first()?;
    let url = frame.get("url").and_then(Value::as_str).unwrap_or("");
    let line = frame.get("lineNumber").and_then(Value::as_i64).unwrap_or(0) + 1;
    (!url.is_empty()).then(|| format!("{url}:{line}"))
}

pub(crate) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
#[path = "cdp_diagnostics_tests.rs"]
mod tests;
