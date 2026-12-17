//! Tailscale P2P WebSocket 会话客户端与双向异步事件泵。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use zhuye_protocol::{Event, EventMsg, RolloutRecord, Submission};

use super::TailscaleRemoteManager;
use super::client::{self, encode_query_val};
use crate::state::MinimalAgent;
use crate::state::remote::RemoteConnectStage;
use crate::state::remote_target::{TailscalePeerEndpoint, tailscale_peer_key};
use crate::state::session_coordinator::remote_meta::{
    extract_model_from_events, summary_from_rollout,
};

const WS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// 单条 Tailscale P2P 远程会话句柄（对标 SSH `RemoteSessionHandle`）。
pub(crate) struct TailscaleSessionHandle {
    pub(crate) peer_key: String,
    pub(crate) endpoint: TailscalePeerEndpoint,
    pub(crate) cwd: parking_lot::Mutex<String>,
    pub(crate) connected: Arc<AtomicBool>,
    pub(crate) disconnect_reason: parking_lot::Mutex<Option<String>>,
    pub(crate) sub_tx: mpsc::UnboundedSender<Submission>,
    pub(crate) cancel: CancellationToken,
}

impl TailscaleSessionHandle {
    pub(crate) fn current_cwd(&self) -> String {
        self.cwd.lock().clone()
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    pub(crate) fn disconnect_reason(&self) -> Option<String> {
        self.disconnect_reason.lock().clone()
    }

    pub(crate) fn send_submission(&self, submission: Submission) -> anyhow::Result<()> {
        if !self.is_connected() {
            let reason = self
                .disconnect_reason()
                .unwrap_or_else(|| "Tailscale P2P 连接已断开".to_string());
            anyhow::bail!("Tailscale P2P 会话已断开（{reason}），请重新连接后再发送");
        }
        self.sub_tx
            .send(submission)
            .map_err(|_| anyhow::anyhow!("Tailscale WebSocket 发送队列已关闭"))
    }
}

fn to_ws_url(
    ep: &TailscalePeerEndpoint,
    cwd: &str,
    resume_sid: Option<&str>,
) -> Result<String, String> {
    let trimmed = ep.base_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        trimmed.to_string()
    } else {
        return Err(format!("无效的对端 URL: {}", ep.base_url));
    };
    let mut query = vec![format!("workspace={}", encode_query_val(cwd))];
    if let Some(sid) = resume_sid.map(str::trim).filter(|s| !s.is_empty()) {
        query.push(format!("session_id={}", encode_query_val(sid)));
    }
    if let Some(tok) = ep
        .auth_token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        query.push(format!("token={}", encode_query_val(tok)));
    }
    Ok(format!("{ws_base}/v1/ws/session?{}", query.join("&")))
}

/// 通过 `/v1/ws/session` 建立或恢复一条跨桌面 P2P 会话。
pub(crate) async fn connect_or_resume_ws(
    agent: &MinimalAgent,
    endpoint: &TailscalePeerEndpoint,
    cwd: &str,
    resume_sid: Option<&str>,
    progress_tx: Option<&mpsc::UnboundedSender<RemoteConnectStage>>,
) -> Result<String, String> {
    let clean_cwd = cwd.trim();
    if clean_cwd.is_empty() {
        return Err("请选择或输入对端工作区目录".into());
    }
    if let Some(tx) = progress_tx {
        let _ = tx.send(RemoteConnectStage::Connecting);
    }

    let ws_url = to_ws_url(endpoint, clean_cwd, resume_sid)?;
    let (mut ws, _) = tokio::time::timeout(WS_HANDSHAKE_TIMEOUT, connect_async(&ws_url))
        .await
        .map_err(|_| format!("连接对端 {} 超时", endpoint.display_name))?
        .map_err(|e| format!("连接对端 {} WebSocket 失败: {e}", endpoint.display_name))?;

    let mut pre_events = Vec::new();
    let configured_sid = tokio::time::timeout(WS_HANDSHAKE_TIMEOUT, async {
        while let Some(frame) = ws.next().await {
            let msg = frame.map_err(|e| format!("读取对端握手帧失败: {e}"))?;
            let txt = match msg {
                Message::Text(t) => t,
                Message::Close(_) => return Err("对端在握手完成前关闭了会话".into()),
                _ => continue,
            };
            let ev: Event =
                serde_json::from_str(&txt).map_err(|e| format!("解析对端握手事件失败: {e}"))?;
            match &ev.msg {
                EventMsg::SessionConfigured(sc) => {
                    let sid = sc.session_id.to_string();
                    pre_events.push(ev);
                    return Ok(sid);
                }
                EventMsg::Error(err) => {
                    return Err(format!("对端拒绝建立会话: {}", err.message));
                }
                _ => pre_events.push(ev),
            }
        }
        Err("对端未下发 SessionConfigured".to_string())
    })
    .await
    .map_err(|_| "等待对端 SessionConfigured 握手超时".to_string())??;

    let peer_key = tailscale_peer_key(&endpoint.node_id);
    let model = extract_model_from_events(&pre_events);

    let (records, meta) = if let Some(rsid) = resume_sid.filter(|s| !s.is_empty()) {
        let recs: Vec<RolloutRecord> = client::replay_records(endpoint, rsid)
            .await
            .unwrap_or_default();
        let m = summary_from_rollout(&recs);
        (Some(recs), m)
    } else {
        (None, Default::default())
    };

    let (sub_tx, mut sub_rx) = mpsc::unbounded_channel::<Submission>();
    let connected = Arc::new(AtomicBool::new(true));
    let cancel = CancellationToken::new();
    let handle = Arc::new(TailscaleSessionHandle {
        peer_key: peer_key.clone(),
        endpoint: endpoint.clone(),
        cwd: parking_lot::Mutex::new(clean_cwd.to_string()),
        connected: connected.clone(),
        disconnect_reason: parking_lot::Mutex::new(None),
        sub_tx,
        cancel: cancel.clone(),
    });

    // 注册端点并写入会话元数据
    agent
        .sessions()
        .upsert_remote_session_meta(crate::state::RemoteSessionSummary {
            session_id: configured_sid.clone(),
            model: if model.is_empty() {
                meta.model.unwrap_or_default()
            } else {
                model
            },
            started_at: meta.started_at.unwrap_or_else(chrono::Utc::now),
            message_count: meta.message_count,
            title: meta.title,
            workspace: Some(clean_cwd.to_string()),
            host: peer_key.clone(),
        });

    {
        let mut manager = agent.inner.remote_manager.lock().await;
        let ts_mgr: &mut TailscaleRemoteManager = &mut manager.tailscale;
        ts_mgr.endpoints.insert(peer_key.clone(), endpoint.clone());
        ts_mgr
            .sessions
            .insert(configured_sid.clone(), handle.clone());
        if let Some(recs) = records {
            ts_mgr.rollout_cache.insert(configured_sid.clone(), recs);
        }
    }

    let is_fg =
        crate::state::remote::foreground_remote(agent).as_deref() == Some(configured_sid.as_str());
    for ev in pre_events {
        agent
            .sessions()
            .emit_scoped_remote_event(&configured_sid, is_fg, ev);
    }

    let agent_c = agent.clone();
    let sid_c = configured_sid.clone();
    let h_c = handle.clone();
    agent.spawn_task(async move {
        let (mut ws_sink, mut ws_stream) = ws.split();
        let mut close_reason: Option<String> = None;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = ws_sink.close().await;
                    break;
                }
                maybe_sub = sub_rx.recv() => {
                    match maybe_sub {
                        Some(sub) => {
                            let is_shutdown = matches!(sub.op, zhuye_protocol::Op::Shutdown);
                            match serde_json::to_string(&sub) {
                                Ok(txt) => {
                                    if let Err(e) = ws_sink.send(Message::Text(txt.into())).await {
                                        close_reason = Some(format!("发送上行消息失败: {e}"));
                                        break;
                                    }
                                    if is_shutdown {
                                        let _ = ws_sink.close().await;
                                        break;
                                    }
                                }
                                Err(e) => {
                                    close_reason = Some(format!("序列化消息失败: {e}"));
                                    break;
                                }
                            }
                        }
                        None => break,
                    }
                }
                maybe_msg = ws_stream.next() => {
                    match maybe_msg {
                        Some(Ok(Message::Text(txt))) => {
                            if let Ok(ev) = serde_json::from_str::<Event>(&txt) {
                                let fg_now = crate::state::remote::foreground_remote(&agent_c)
                                    .as_deref() == Some(sid_c.as_str());
                                agent_c.sessions().emit_scoped_remote_event(&sid_c, fg_now, ev);
                            }
                        }
                        Some(Ok(Message::Close(frame))) => {
                            close_reason = frame.map(|f| f.reason.to_string()).filter(|s| !s.is_empty());
                            break;
                        }
                        Some(Err(e)) => {
                            close_reason = Some(format!("Tailscale WebSocket 断开: {e}"));
                            break;
                        }
                        None => {
                            close_reason = Some("对端已关闭 WebSocket 会话".into());
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        h_c.connected.store(false, Ordering::Release);
        *h_c.disconnect_reason.lock() = close_reason.clone();
        if let Some(reason) = close_reason {
            let fg_now =
                crate::state::remote::foreground_remote(&agent_c).as_deref() == Some(sid_c.as_str());
            agent_c.sessions().emit_scoped_remote_event(
                &sid_c,
                fg_now,
                Event {
                    id: zhuye_protocol::EVENT_ID_NONE.to_string(),
                    seq: 0,
                    msg: EventMsg::Error(zhuye_protocol::ErrorEvent {
                        code: "tailscale_ws_disconnected".into(),
                        message: reason,
                        details: None,
                    }),
                },
            );
        }
    });

    Ok(configured_sid)
}
