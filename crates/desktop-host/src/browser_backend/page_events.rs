//! 单标签页持久 CDP WebSocket 会话的命令调度、响应分发与事件处理。

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::SinkExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use zhuye_browser_ipc::BrowserTabId;

use super::cdp_diagnostics::parse_cdp_events;
use super::engine::EngineEvent;
use super::input;
use super::page::{PageCommand, PendingKind, css_viewport_of, frame_ack, push_screencast_frame};
use crate::HostPlatformSink;

pub(super) async fn handle_page_cmd<S>(
    cmd: PageCommand,
    ws_sink: &mut S,
    pending: &mut HashMap<u64, PendingKind>,
    next_id: &mut u64,
    viewport: Option<(f64, f64)>,
) where
    S: futures_util::Sink<Message> + Unpin,
{
    let id = *next_id;
    *next_id += 1;

    match cmd {
        PageCommand::Cdp {
            session_id,
            method,
            params,
            reply,
        } => {
            let mut packet = json!({"id": id, "method": method, "params": params});
            if let Some(sid) = session_id {
                packet["sessionId"] = json!(sid);
            }
            if ws_sink
                .send(Message::Text(packet.to_string().into()))
                .await
                .is_ok()
            {
                pending.insert(id, PendingKind::Cdp(reply));
            } else {
                let _ = reply.send(Err("浏览器连接已断开".to_string()));
            }
        }
        PageCommand::SetDevice {
            width,
            height,
            scale_factor,
            reply,
        } => {
            let (method, params) = if width == 0 || height == 0 {
                ("Emulation.clearDeviceMetricsOverride", json!({}))
            } else {
                (
                    "Emulation.setDeviceMetricsOverride",
                    json!({
                        "width": width,
                        "height": height,
                        "deviceScaleFactor": scale_factor.max(1.0),
                        "mobile": false
                    }),
                )
            };
            if ws_sink
                .send(Message::Text(
                    json!({"id": id, "method": method, "params": params})
                        .to_string()
                        .into(),
                ))
                .await
                .is_ok()
            {
                pending.insert(id, PendingKind::Device(reply));
            } else {
                let _ = reply.send(Err("浏览器连接已断开".to_string()));
            }
        }
        PageCommand::SetVisible { visible, reply } => {
            let (method, params) = if visible {
                (
                    "Page.startScreencast",
                    json!({
                        "format": "jpeg",
                        "quality": 78,
                        "maxWidth": viewport.map_or(1280, |(w, _)| (w as u32).max(320)),
                        "maxHeight": viewport.map_or(800, |(_, h)| (h as u32).max(240)),
                        "everyNthFrame": 1
                    }),
                )
            } else {
                ("Page.stopScreencast", json!({}))
            };
            if ws_sink
                .send(Message::Text(
                    json!({"id": id, "method": method, "params": params})
                        .to_string()
                        .into(),
                ))
                .await
                .is_ok()
            {
                pending.insert(id, PendingKind::Simple(reply));
            } else {
                let _ = reply.send(Err("浏览器页面连接已断开".to_string()));
            }
        }
        PageCommand::Input { event, reply } => {
            let streaming = matches!(
                event,
                crate::browser_backend::input::BrowserInputEvent::MouseMove { .. }
                    | crate::browser_backend::input::BrowserInputEvent::MouseWheel { .. }
            );
            let vp = viewport.unwrap_or((1280.0, 800.0));
            let (method, params) = input::to_cdp_command(&event, vp);
            if ws_sink
                .send(Message::Text(
                    json!({"id": id, "method": method, "params": params})
                        .to_string()
                        .into(),
                ))
                .await
                .is_ok()
            {
                if streaming {
                    let _ = reply.send(Ok(()));
                } else {
                    pending.insert(id, PendingKind::Input(reply));
                }
            } else {
                let _ = reply.send(Err("浏览器连接已断开".to_string()));
            }
        }
    }
}

pub(super) async fn resolve_pending<S>(
    entry: PendingKind,
    v: &Value,
    ws_sink: &mut S,
    pending: &mut HashMap<u64, PendingKind>,
    next_id: &mut u64,
    viewport: &mut Option<(f64, f64)>,
) where
    S: futures_util::Sink<Message> + Unpin,
{
    match entry {
        PendingKind::Cdp(tx) => {
            let res = if let Some(err) = v.get("error") {
                Err(format!("CDP 错误: {err}"))
            } else {
                Ok(v.get("result").cloned().unwrap_or(Value::Null))
            };
            let _ = tx.send(res);
        }
        PendingKind::Input(tx) | PendingKind::Simple(tx) => {
            let res = v
                .get("error")
                .map_or(Ok(()), |e| Err(format!("CDP 错误: {e}")));
            let _ = tx.send(res);
        }
        PendingKind::Device(tx) => {
            if let Some(err) = v.get("error") {
                let _ = tx.send(Err(format!("CDP 错误: {err}")));
            } else {
                let metrics_id = *next_id;
                *next_id += 1;
                if ws_sink
                    .send(Message::Text(
                        json!({"id": metrics_id, "method": "Page.getLayoutMetrics", "params": {}})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .is_ok()
                {
                    pending.insert(metrics_id, PendingKind::DeviceMetrics(tx));
                } else {
                    let _ = tx.send(Err("浏览器连接已断开".to_string()));
                }
            }
        }
        PendingKind::DeviceMetrics(tx) => {
            if let Some(size) = css_viewport_of(v) {
                *viewport = Some(size);
                let _ = tx.send(Ok(()));
            } else {
                let _ = tx.send(Err("页面视口尺寸读取失败".to_string()));
            }
        }
    }
}

pub(super) async fn handle_cdp_event<S>(
    tab_id: &BrowserTabId,
    v: &Value,
    ws_sink: &mut S,
    sink: &Arc<dyn HostPlatformSink>,
    events_tx: &mpsc::UnboundedSender<EngineEvent>,
) where
    S: futures_util::Sink<Message> + Unpin,
{
    let method = v.get("method").and_then(Value::as_str).unwrap_or_default();
    let session_id = v.get("sessionId").and_then(Value::as_str);
    let params = v.get("params").unwrap_or(&Value::Null);

    if method == "Page.screencastFrame" {
        if let Some(ack) = frame_ack(v) {
            let _ = ws_sink.send(ack).await;
        }
        if let Some(data) = params.get("data").and_then(Value::as_str) {
            push_screencast_frame(sink.as_ref(), tab_id, data);
        }
        return;
    }

    if method == "Page.javascriptDialogOpening" {
        let _ = ws_sink
            .send(Message::Text(
                json!({"id": 9_900_099u64, "method": "Page.handleJavaScriptDialog", "params": {"accept": true}})
                    .to_string()
                    .into(),
            ))
            .await;
    }

    if method == "Page.frameNavigated" && session_id.is_none() {
        let _ = ws_sink
            .send(Message::Text(
                json!({"id": 4, "method": "Page.getLayoutMetrics", "params": {}})
                    .to_string()
                    .into(),
            ))
            .await;
    }

    for ev in parse_cdp_events(tab_id, session_id, method, params) {
        let _ = events_tx.send(ev);
    }
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;

    use super::*;
    use crate::browser_backend::page::connect_page_session;

    #[test]
    fn frame_ack_keeps_numeric_session_id() {
        let frame = json!({"params": {"sessionId": 42}});
        let Message::Text(text) = frame_ack(&frame).unwrap() else {
            panic!("确认消息应为文本")
        };
        let ack: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(ack["params"]["sessionId"], 42);
        assert!(frame_ack(&json!({"params": {"sessionId": "42"}})).is_none());
    }

    #[tokio::test]
    async fn start_reports_cdp_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            let _ = ws.next().await;
            ws.send(Message::Text(
                json!({"id": 1, "error": {"message": "failed"}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        });
        let result = connect_page_session(&format!("ws://{addr}"), (1280, 800)).await;
        assert!(matches!(result, Err(error) if error.contains("failed")));
        server.await.unwrap();
    }
}
