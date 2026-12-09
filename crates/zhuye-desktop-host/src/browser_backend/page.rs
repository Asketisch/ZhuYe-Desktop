//! 单标签页持久 CDP WebSocket 会话循环（多路复用：帧流 + 原生输入 + 任意 CDP 命令 + 事件上报）。
//!
//! 每个活跃或停泊（Parked）的标签页持有各自一条持久 WebSocket：
//! - **帧流**：`Page.startScreencast` / `Page.stopScreencast` 随可见性启停，收到帧后立即 ack，
//!   在当前 Tokio 任务内直接解码 Base64 为纯 JPEG 字节（无 Base64 字符串往返）推送前端；
//! - **输入与视口**：同连接下发 `Input.*` 与 `Emulation.setDeviceMetricsOverride`；
//! - **通用 CDP**：同连接多路复用任意 `send_cdp` 请求（通过自增 id 与 `pending` 表回填 `oneshot`）。

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::BrowserTabId;

use super::engine::EngineEvent;
use super::input::BrowserInputEvent;
use super::page_events::{handle_cdp_event, handle_page_cmd, resolve_pending};
use crate::HostPlatformSink;
use crate::domain::browser::frame::BrowserFramePayload;
use crate::domain::codec::base64_decode;

type PageSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// 投递到持久页面会话的命令。
pub enum PageCommand {
    /// 执行任意页面级（或扁平 OOPIF 子帧）CDP 方法并回传 `result`。
    Cdp {
        session_id: Option<String>,
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    /// 注入原生输入事件。
    Input {
        event: BrowserInputEvent,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// 调整页面设备模拟视口尺寸与 DPR。
    SetDevice {
        width: u32,
        height: u32,
        scale_factor: f32,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// 切换可见性：`visible = false` 停视频流省电（Parked），保持 WebSocket 存活。
    SetVisible {
        visible: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
}

pub(super) enum PendingKind {
    Cdp(oneshot::Sender<Result<Value, String>>),
    Input(oneshot::Sender<Result<(), String>>),
    Device(oneshot::Sender<Result<(), String>>),
    DeviceMetrics(oneshot::Sender<Result<(), String>>),
    Simple(oneshot::Sender<Result<(), String>>),
}

pub(super) fn frame_ack(frame: &Value) -> Option<Message> {
    let id = frame.pointer("/params/sessionId")?.as_u64()?;
    Some(Message::Text(
        json!({"id": 3, "method": "Page.screencastFrameAck", "params": {"sessionId": id}})
            .to_string()
            .into(),
    ))
}

pub(super) fn css_viewport_of(reply: &Value) -> Option<(f64, f64)> {
    let result = reply.get("result")?;
    for key in [
        "cssVisualViewport",
        "cssLayoutViewport",
        "layoutViewport",
        "visualViewport",
    ] {
        let Some(vp) = result.get(key) else { continue };
        let w = vp.get("clientWidth").and_then(Value::as_f64)?;
        let h = vp.get("clientHeight").and_then(Value::as_f64)?;
        if w > 0.0 && h > 0.0 {
            return Some((w, h));
        }
    }
    None
}

/// 连接页面级 WebSocket 并启动 screencast 帧流。
pub(super) async fn connect_page_session(
    url: &str,
    viewport: (u32, u32),
) -> Result<(PageSocket, Option<String>), String> {
    let max_w = viewport.0.max(320);
    let max_h = viewport.1.max(240);
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (mut ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|err| format!("浏览器页面连接失败: {err}"))?;
        ws.send(Message::Text(
            json!({
                "id": 1,
                "method": "Page.startScreencast",
                "params": {
                    "format": "jpeg",
                    "quality": 78,
                    "maxWidth": max_w,
                    "maxHeight": max_h,
                    "everyNthFrame": 1
                }
            })
            .to_string()
            .into(),
        ))
        .await
        .map_err(|err| format!("启动浏览器画面失败: {err}"))?;

        let mut early_frame = None;
        while let Some(message) = ws.next().await {
            let message = message.map_err(|err| format!("浏览器画面连接中断: {err}"))?;
            let Message::Text(text) = message else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if value.get("id").and_then(Value::as_u64) == Some(1) {
                if let Some(error) = value.get("error") {
                    return Err(format!("启动浏览器画面失败: {error}"));
                }
                return Ok((ws, early_frame));
            }
            if value.get("method").and_then(Value::as_str) == Some("Page.screencastFrame") {
                if let Some(ack) = frame_ack(&value) {
                    ws.send(ack)
                        .await
                        .map_err(|err| format!("确认浏览器画面失败: {err}"))?;
                }
                if let Some(data) = value.pointer("/params/data").and_then(Value::as_str) {
                    early_frame = Some(data.to_string());
                }
            }
        }
        Err("浏览器画面连接已关闭".to_string())
    })
    .await
    .map_err(|_| "等待浏览器画面启动超时".to_string())?
}

/// 推流一帧截屏（GPUI 优先走无 Base64 二进制，桥接端走原 Base64）。
pub(super) fn push_screencast_frame(
    sink: &dyn HostPlatformSink,
    tab_id: &BrowserTabId,
    base64_data: &str,
) {
    if sink.prefers_binary_browser_frames() {
        if let Some(bytes) = base64_decode(base64_data) {
            sink.emit_browser_frame_v2(BrowserFramePayload::EncodedJpeg {
                tab_id: tab_id.clone(),
                width: None,
                height: None,
                bytes: Arc::from(bytes),
            });
        }
    } else {
        sink.emit_browser_frame(base64_data);
    }
}

/// 标签页持久 WebSocket 会话主循环。
pub(super) async fn run_page_session(
    tab_id: BrowserTabId,
    ws: PageSocket,
    sink: Arc<dyn HostPlatformSink>,
    events_tx: mpsc::UnboundedSender<EngineEvent>,
    cancel: CancellationToken,
    mut cmd_rx: mpsc::Receiver<PageCommand>,
) {
    const ID_STOP_SCREENCAST: u64 = 2;
    const ID_METRICS: u64 = 4;
    const ID_FOCUS: u64 = 5;

    let (mut ws_sink, mut stream) = ws.split();
    for (id, method, params) in [
        (6u64, "Page.enable", json!({})),
        (7, "Runtime.enable", json!({})),
        (8, "Network.enable", json!({})),
        (
            9,
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }),
        ),
        (
            ID_FOCUS,
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        ),
        (ID_METRICS, "Page.getLayoutMetrics", json!({})),
    ] {
        let _ = ws_sink
            .send(Message::Text(
                json!({"id": id, "method": method, "params": params})
                    .to_string()
                    .into(),
            ))
            .await;
    }

    let mut pending: HashMap<u64, PendingKind> = HashMap::new();
    let mut next_id: u64 = 100;
    let mut viewport: Option<(f64, f64)> = None;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = ws_sink.send(Message::Text(
                    json!({"id": ID_STOP_SCREENCAST, "method": "Page.stopScreencast", "params": {}})
                        .to_string()
                        .into(),
                )).await;
                break;
            }
            cmd = cmd_rx.recv() => {
                let Some(cmd) = cmd else { break; };
                handle_page_cmd(cmd, &mut ws_sink, &mut pending, &mut next_id, viewport).await;
            }
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(text))) => {
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                    if let Some(id) = v.get("id").and_then(Value::as_u64) {
                        if id == ID_METRICS {
                            if let Some(vp) = css_viewport_of(&v) {
                                viewport = Some(vp);
                            }
                            continue;
                        }
                        if let Some(entry) = pending.remove(&id) {
                            resolve_pending(entry, &v, &mut ws_sink, &mut pending, &mut next_id, &mut viewport).await;
                        }
                        continue;
                    }
                    handle_cdp_event(&tab_id, &v, &mut ws_sink, &sink, &events_tx).await;
                }
                Some(Ok(_)) => continue,
                Some(Err(err)) => {
                    let _ = events_tx.send(EngineEvent::EngineFault {
                        tab_id: Some(tab_id.clone()),
                        message: format!("页面 CDP 连接错误: {err}"),
                    });
                    break;
                }
                None => break,
            }
        }
    }
    cancel.cancel();
}
