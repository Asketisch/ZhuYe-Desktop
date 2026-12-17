//! Tailscale WebSocket 交互终端桥接（供 `services/pty.rs` 复用同一 `pty_*` 调用界面）。

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use crate::domain::codec::{base64_decode, base64_encode};
use crate::error::{HostError, HostResult};
use crate::services::pty::PtyEvent;
use crate::state::MinimalAgent;
use crate::state::remote_target::TailscalePeerEndpoint;
use crate::state::tailscale_remote::client::encode_query_val;
use crate::tailscale_server::ws_pty::WsPtyFrame;

struct WsPtyEntry {
    tx: mpsc::UnboundedSender<WsPtyFrame>,
    cancel: CancellationToken,
}

static TS_TERMINALS: LazyLock<Mutex<HashMap<String, WsPtyEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn build_ws_pty_url(
    ep: &TailscalePeerEndpoint,
    cwd: &str,
    cols: u16,
    rows: u16,
) -> Result<String, HostError> {
    let trimmed = ep.base_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return Err(HostError {
            msg: format!("无效的对端 URL: {}", ep.base_url),
        });
    };
    let mut parts = vec![
        format!("workspace={}", encode_query_val(cwd)),
        format!("cols={cols}"),
        format!("rows={rows}"),
    ];
    if let Some(tok) = ep
        .auth_token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        parts.push(format!("token={}", encode_query_val(tok)));
    }
    Ok(format!("{ws_base}/v1/ws/pty?{}", parts.join("&")))
}

/// 连接到对端 `/v1/ws/pty` 并桥接 `PtyEvent` 回调。
pub(crate) async fn start_ws_pty<F>(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    id: String,
    cols: u16,
    rows: u16,
    on_event: F,
) -> HostResult<()>
where
    F: Fn(PtyEvent) + Send + Sync + 'static,
{
    let url = build_ws_pty_url(endpoint, cwd, cols, rows)?;
    let (ws, _) = connect_async(&url).await.map_err(|e| HostError {
        msg: format!("连接 Tailscale 远程终端失败: {e}"),
    })?;
    let (tx, mut rx) = mpsc::unbounded_channel::<WsPtyFrame>();
    let cancel = CancellationToken::new();
    let cancel_task = cancel.clone();
    let id_c = id.clone();
    agent.spawn_task(async move {
        let (mut sink, mut stream) = ws.split();
        loop {
            tokio::select! {
                _ = cancel_task.cancelled() => break,
                Some(frame) = rx.recv() => {
                    if let Ok(txt) = serde_json::to_string(&frame)
                        && sink.send(Message::Text(txt.into())).await.is_err()
                    {
                        break;
                    }
                }
                msg = stream.next() => {
                    match msg {
                        Some(Ok(Message::Text(txt))) => {
                            if let Ok(frame) = serde_json::from_str::<WsPtyFrame>(&txt) {
                                match frame {
                                    WsPtyFrame::Output { data_b64 } => {
                                        if let Some(data) = base64_decode(&data_b64) {
                                            on_event(PtyEvent::Output {
                                                id: id_c.clone(),
                                                data,
                                            });
                                        }
                                    }
                                    WsPtyFrame::Exit { .. } => break,
                                    WsPtyFrame::Error { msg } => {
                                        on_event(PtyEvent::Output {
                                            id: id_c.clone(),
                                            data: format!("\r\n[tailscale pty error] {msg}\r\n").into_bytes(),
                                        });
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        _ => {}
                    }
                }
            }
        }
        if let Ok(mut guard) = TS_TERMINALS.lock() {
            guard.remove(&id_c);
        }
        on_event(PtyEvent::Exit { id: id_c });
    });

    let mut guard = TS_TERMINALS
        .lock()
        .map_err(|e| HostError { msg: e.to_string() })?;
    if guard.contains_key(&id) {
        cancel.cancel();
        return Err(HostError {
            msg: "terminal id already exists".into(),
        });
    }
    guard.insert(id, WsPtyEntry { tx, cancel });
    Ok(())
}

pub(crate) fn try_write(id: &str, data: &[u8]) -> Option<HostResult<()>> {
    let guard = TS_TERMINALS.lock().ok()?;
    let entry = guard.get(id)?;
    let res = entry
        .tx
        .send(WsPtyFrame::Input {
            data_b64: base64_encode(data),
        })
        .map_err(|e| HostError { msg: e.to_string() });
    Some(res)
}

pub(crate) fn try_resize(id: &str, cols: u16, rows: u16) -> Option<HostResult<()>> {
    let guard = TS_TERMINALS.lock().ok()?;
    let entry = guard.get(id)?;
    let res = entry
        .tx
        .send(WsPtyFrame::Resize { cols, rows })
        .map_err(|e| HostError { msg: e.to_string() });
    Some(res)
}

pub(crate) fn try_close(id: &str) -> bool {
    if let Ok(mut guard) = TS_TERMINALS.lock()
        && let Some(entry) = guard.remove(id)
    {
        entry.cancel.cancel();
        return true;
    }
    false
}
