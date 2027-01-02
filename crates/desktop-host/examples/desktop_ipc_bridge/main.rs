//! 纯 Rust 宿主 JSONL 协议桥接器（测试专用 example，不进入生产二进制 `zhuye-desktop`）。
//!
//! 脱离 Tauri WebView 运行时，直接装配 [`MinimalAgent`]、`BridgeSink` 与前/后台及
//! 旁路事件转发泵，通过 `stdin`/`stdout` JSONL 向 `tests/live/desktop_e2e_run.py`
//! 暴露完整宿主机服务能力面与实时协议事件流。

mod core;
mod ext;
mod helpers;
mod ops;
mod ops_remote;
mod ops_workflows;
mod work;

use std::any::Any;
use std::io::{BufRead, BufWriter, Write};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_desktop_host::{BoxFuture, HostPlatformSink};
use zhuye_protocol::{Event, ThreadId};

#[derive(Debug, Deserialize)]
struct BridgeRequest {
    id: String,
    cmd: String,
    #[serde(default)]
    args: Value,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BridgeMessage {
    Ready {
        ready: bool,
        has_model: bool,
        model: String,
        workspace: String,
        degraded_reason: Option<String>,
        scoped: bool,
    },
    Response {
        id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<Value>,
    },
    Event {
        channel: String,
        payload: Value,
    },
}

struct BridgeSink {
    tokio_handle: tokio::runtime::Handle,
    out_tx: Sender<Option<BridgeMessage>>,
}

impl HostPlatformSink for BridgeSink {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn emit_agent_event(&self, event: Event) {
        if let Ok(payload) = serde_json::to_value(&event) {
            let _ = self.out_tx.send(Some(BridgeMessage::Event {
                channel: "zhuye_event".into(),
                payload,
            }));
        }
    }

    fn emit_browser_frame(&self, base64_jpeg: &str) {
        let _ = self.out_tx.send(Some(BridgeMessage::Event {
            channel: "zhuye_browser_frame".into(),
            payload: json!({ "data": base64_jpeg }),
        }));
    }

    fn spawn_task(&self, fut: BoxFuture) {
        self.tokio_handle.spawn(fut);
    }
}

fn spawn_stdout_writer() -> (Sender<Option<BridgeMessage>>, std::thread::JoinHandle<()>) {
    let (tx, rx) = channel::<Option<BridgeMessage>>();
    let handle = std::thread::spawn(move || {
        let stdout = std::io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        while let Ok(Some(msg)) = rx.recv() {
            if let Ok(line) = serde_json::to_string(&msg)
                && (writeln!(writer, "{line}").is_err() || writer.flush().is_err())
            {
                break;
            }
        }
        let _ = writer.flush();
    });
    (tx, handle)
}

fn spawn_foreground_forwarder(
    handle: &tokio::runtime::Handle,
    mut rx: broadcast::Receiver<Event>,
    out_tx: Sender<Option<BridgeMessage>>,
) {
    handle.spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if let Ok(payload) = serde_json::to_value(&event) {
                        let _ = out_tx.send(Some(BridgeMessage::Event {
                            channel: "zhuye_event".into(),
                            payload,
                        }));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(dropped)) => {
                    let _ = out_tx.send(Some(BridgeMessage::Event {
                        channel: "zhuye_event_gap".into(),
                        payload: json!({ "dropped": dropped, "scope": "foreground" }),
                    }));
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn spawn_background_forwarder(
    handle: &tokio::runtime::Handle,
    mut rx: broadcast::Receiver<(ThreadId, Event)>,
    out_tx: Sender<Option<BridgeMessage>>,
) {
    handle.spawn(async move {
        loop {
            match rx.recv().await {
                Ok((session_id, event)) => {
                    let payload = json!({ "session_id": session_id, "event": event });
                    let _ = out_tx.send(Some(BridgeMessage::Event {
                        channel: "zhuye_session_event".into(),
                        payload,
                    }));
                }
                Err(broadcast::error::RecvError::Lagged(dropped)) => {
                    let _ = out_tx.send(Some(BridgeMessage::Event {
                        channel: "zhuye_event_gap".into(),
                        payload: json!({ "dropped": dropped, "scope": "background" }),
                    }));
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

async fn dispatch_command(agent: &MinimalAgent, cmd: &str, args: Value) -> Result<Value, Value> {
    if let Some(res) = core::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    if let Some(res) = work::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    if let Some(res) = ops::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    if let Some(res) = ops_workflows::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    if let Some(res) = ops_remote::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    if let Some(res) = ext::try_dispatch(agent, cmd, &args).await {
        return res;
    }
    Err(json!({ "msg": format!("unknown bridge command: {cmd}") }))
}

fn main() {
    // 作用域事件转发与 __flush_scoped 屏障只在测试客户端显式开启时可用；
    // ready 帧自报该能力，驱动据此决定是否排空，避免把「未启用」误判成故障。
    let scoped_events = std::env::var_os("ZHUYE_BRIDGE_SCOPED").is_some();
    if std::env::var("ZHUYE_BRIDGE_LOG").as_deref() == Ok("1") {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("build desktop_ipc_bridge tokio runtime");

    let (out_tx, writer_handle) = spawn_stdout_writer();
    let sink: Arc<dyn HostPlatformSink> = Arc::new(BridgeSink {
        tokio_handle: rt.handle().clone(),
        out_tx: out_tx.clone(),
    });

    let agent = match MinimalAgent::try_new_empty() {
        Ok(agent) => agent,
        Err(err) => {
            eprintln!("{err}");
            let _ = out_tx.send(Some(BridgeMessage::Ready {
                ready: false,
                has_model: false,
                model: String::new(),
                workspace: String::new(),
                degraded_reason: Some(err),
                scoped: scoped_events,
            }));
            drop(out_tx);
            let _ = writer_handle.join();
            std::process::exit(1);
        }
    };
    agent.set_tokio_handle(rt.handle().clone());
    agent.set_platform_sink(Arc::clone(&sink));

    rt.block_on(async {
        agent.install_agent_thread().await;
    });

    spawn_foreground_forwarder(rt.handle(), agent.subscribe_session(), out_tx.clone());
    spawn_background_forwarder(rt.handle(), agent.subscribe_background(), out_tx.clone());
    // 仅测试客户端按需订阅。先订阅再发 ready，防止回执抢在命令响应之前。
    let (flush_tx, mut flush_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    if scoped_events {
        let mut rx = agent.subscribe_scoped_events();
        let tx = out_tx.clone();
        rt.spawn(async move {
            loop {
                // 优先排空已经广播的事件，屏障的应答排在同一输出队列中。
                let frame = tokio::select! {
                    biased;
                    event = rx.recv() => match event {
                        Ok(item) => BridgeMessage::Event {
                            channel: "zhuye_scoped_event".into(),
                            payload: json!({"session_id": item.session_id.as_deref(), "event": item.event}),
                        },
                        Err(broadcast::error::RecvError::Lagged(dropped)) => BridgeMessage::Event {
                            channel: "zhuye_event_gap".into(),
                            payload: json!({"scope": "scoped", "dropped": dropped}),
                        },
                        Err(broadcast::error::RecvError::Closed) => break,
                    },
                    request = flush_rx.recv() => {
                        let Some(id) = request else { break };
                        BridgeMessage::Response { id, ok: true, result: Some(Value::Null), error: None }
                    }
                };
                if tx.send(Some(frame)).is_err() {
                    break;
                }
            }
        });
    } else {
        drop(flush_rx);
    }
    agent.spawn_side_channel_forwarder(sink);

    let status = agent.agent_status();
    let _ = out_tx.send(Some(BridgeMessage::Ready {
        ready: status.ready,
        has_model: status.has_model,
        model: status.model,
        workspace: status.workspace,
        degraded_reason: status.degraded_reason,
        scoped: scoped_events,
    }));

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(raw) = line else {
            break;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: BridgeRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let _ = out_tx.send(Some(BridgeMessage::Response {
                    id: String::new(),
                    ok: false,
                    result: None,
                    error: Some(json!({ "msg": format!("invalid bridge request: {err}") })),
                }));
                continue;
            }
        };
        if req.cmd == "__flush_scoped" {
            if let Err(err) = flush_tx.send(req.id) {
                let _ = out_tx.send(Some(BridgeMessage::Response {
                    id: err.0,
                    ok: false,
                    result: None,
                    error: Some(json!({"msg": "作用域事件未启用或已断开"})),
                }));
            }
            continue;
        }
        if req.cmd == "__bridge_exit" {
            let _ = out_tx.send(Some(BridgeMessage::Response {
                id: req.id,
                ok: true,
                result: Some(Value::Null),
                error: None,
            }));
            break;
        }
        let agent_cloned = agent.clone();
        let tx_cloned = out_tx.clone();
        rt.spawn(async move {
            let msg = match dispatch_command(&agent_cloned, &req.cmd, req.args).await {
                Ok(result) => BridgeMessage::Response {
                    id: req.id,
                    ok: true,
                    result: Some(result),
                    error: None,
                },
                Err(error) => BridgeMessage::Response {
                    id: req.id,
                    ok: false,
                    result: None,
                    error: Some(error),
                },
            };
            let _ = tx_cloned.send(Some(msg));
        });
    }

    let _ = out_tx.send(None);
    let _ = writer_handle.join();
    rt.shutdown_background();
    std::process::exit(0);
}
