//! 无头桌面 IPC 桥接器（测试专用 example，不进入生产二进制 `zhuye-desktop`）。
//!
//! ## 定位
//!
//! 使用与 `src-tauri/tests/common/mod.rs` 完全一致的 `tauri::test::mock_builder()`
//! 装配**生产唯一** `zhuye_desktop_lib::configure()` 命令注册表、`MinimalAgent`
//! 宿主、前/后台事件转发器与侧通道终态补发器，但不创建任何图形窗口，而是通过
//! `stdin`/`stdout` JSONL 协议向外部无头端到端驱动（`tests/live/desktop_e2e_run.py`）
//! 暴露全量真实 Tauri IPC 命令与事件流。
//!
//! ## 隔离契约
//!
//! 本进程直接使用调用方（测试套件）注入的 `HOME`、`ZHUYE_HOME`、`cwd` 与环境
//! 变量，不主动覆盖工作区、不写入开发者真实 `~/.zhuye`。所有诊断日志严格写入
//! `stderr`，避免污染 `stdout` 的 JSONL 协议通道。

use std::io::{BufRead, BufWriter, Write};
use std::sync::mpsc::{Sender, channel};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::ipc::{CallbackFn, InvokeBody, InvokeError, InvokeResponse, OwnedInvokeResponder};
use tauri::test::{INVOKE_KEY, MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tauri::{Listener, Manager};

use zhuye_desktop_lib::state::MinimalAgent;

/// 外部输入到桥接器的命令请求（stdin JSONL）。
#[derive(Debug, Deserialize)]
struct BridgeRequest {
    id: String,
    cmd: String,
    #[serde(default)]
    args: Value,
}

/// 桥接器输出到驱动端的消息（stdout JSONL）。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum BridgeMessage {
    /// 初始化完成信号（AgentThread 与事件转发器已全部就绪）。
    Ready {
        ready: bool,
        has_model: bool,
        model: String,
        workspace: String,
        degraded_reason: Option<String>,
    },
    /// IPC 命令回执。
    Response {
        id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<Value>,
    },
    /// 来自 Tauri 事件通道的实时推送（`zhuye_event` / `zhuye_session_event` / `zhuye_event_gap`）。
    Event { channel: String, payload: Value },
}

/// 启动专用 stdout JSONL 写线程，确保多线程并发响应与事件按行原子写出。
///
/// 使用 `Option<BridgeMessage>` 通道：发送 `None` 作为显式关机哨兵，避免 `app`
/// 事件监听器持有的 `Sender` 克隆阻塞 `join()`。
fn spawn_stdout_writer() -> (Sender<Option<BridgeMessage>>, std::thread::JoinHandle<()>) {
    let (tx, rx) = channel::<Option<BridgeMessage>>();
    let handle = std::thread::spawn(move || {
        let stdout = std::io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        while let Ok(Some(msg)) = rx.recv() {
            if let Ok(line) = serde_json::to_string(&msg) {
                if writeln!(writer, "{line}").is_err() || writer.flush().is_err() {
                    break;
                }
            }
        }
        let _ = writer.flush();
    });
    (tx, handle)
}

/// 注册指定事件通道的转发监听器。
fn attach_event_listener(
    app: &tauri::App<MockRuntime>,
    channel_name: &str,
    out_tx: &Sender<Option<BridgeMessage>>,
) {
    let ch = channel_name.to_string();
    let tx = out_tx.clone();
    app.listen(channel_name, move |event| {
        let payload = serde_json::from_str::<Value>(event.payload())
            .unwrap_or_else(|_| Value::String(event.payload().to_string()));
        let _ = tx.send(Some(BridgeMessage::Event {
            channel: ch.clone(),
            payload,
        }));
    });
}

/// 通过真实 `generate_handler!` 注册表非阻塞投递单条 IPC 命令。
fn dispatch_ipc(
    webview: &tauri::WebviewWindow<MockRuntime>,
    req: BridgeRequest,
    out_tx: Sender<Option<BridgeMessage>>,
) {
    let url = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let body = match req.args {
        Value::Null => serde_json::json!({}),
        other => other,
    };
    let request = InvokeRequest {
        cmd: req.cmd,
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: url.parse().expect("parse invoke url"),
        body: InvokeBody::Json(body),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    let id = req.id;
    let responder: Box<OwnedInvokeResponder<MockRuntime>> =
        Box::new(move |_webview, _cmd, response, _cb, _err| {
            let msg = match response {
                InvokeResponse::Ok(body) => BridgeMessage::Response {
                    id: id.clone(),
                    ok: true,
                    result: Some(body.deserialize::<Value>().unwrap_or(Value::Null)),
                    error: None,
                },
                InvokeResponse::Err(InvokeError(err)) => BridgeMessage::Response {
                    id: id.clone(),
                    ok: false,
                    result: None,
                    error: Some(err),
                },
            };
            let _ = out_tx.send(Some(msg));
        });
    webview.clone().on_message(request, responder);
}

fn main() {
    // 若开启桥接调试日志，必须写向 stderr，绝不能污染 stdout JSONL 通道。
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
    // 将 Tauri 内部 async_runtime 绑定到同一进程级 tokio runtime，避免生命周期错位。
    tauri::async_runtime::set(rt.handle().clone());

    let app = zhuye_desktop_lib::configure(mock_builder())
        .build(mock_context(noop_assets()))
        .expect("build mock app with production configure()");

    // 安装 AgentThread（解析 model_spec、建 ModelRegistry、起 cron/autopilot/MCP）。
    rt.block_on(async {
        app.state::<MinimalAgent>().install_agent_thread().await;
    });

    // 与生产 setup 对齐：挂载前台事件通道、后台会话事件通道及侧通道终态补发器。
    {
        let agent = app.state::<MinimalAgent>().inner().clone();
        let app_handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let session_rx = agent.subscribe_session();
            zhuye_desktop_lib::events::forward_agent_events(app_handle, session_rx).await;
        });
    }
    {
        let agent = app.state::<MinimalAgent>().inner().clone();
        let app_handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let background_rx = agent.subscribe_background();
            zhuye_desktop_lib::events::forward_background_events(app_handle, background_rx).await;
        });
    }
    {
        let registry = app.state::<MinimalAgent>().side_channel_registry();
        zhuye_desktop_lib::state::side_channel_forwarder::spawn_side_channel_forwarder(
            app.handle().clone(),
            &registry,
        );
    }

    let (out_tx, writer_handle) = spawn_stdout_writer();
    attach_event_listener(&app, "zhuye_event", &out_tx);
    attach_event_listener(&app, "zhuye_session_event", &out_tx);
    attach_event_listener(&app, "zhuye_event_gap", &out_tx);

    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("build mock main webview");

    // 告知外部驱动桥接器已就绪。
    let status = app.state::<MinimalAgent>().agent_status();
    let _ = out_tx.send(Some(BridgeMessage::Ready {
        ready: status.ready,
        has_model: status.has_model,
        model: status.model,
        workspace: status.workspace,
        degraded_reason: status.degraded_reason,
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
            Ok(req) => req,
            Err(err) => {
                let _ = out_tx.send(Some(BridgeMessage::Response {
                    id: String::new(),
                    ok: false,
                    result: None,
                    error: Some(
                        serde_json::json!({ "msg": format!("invalid bridge request: {err}") }),
                    ),
                }));
                continue;
            }
        };
        if req.cmd == "__bridge_exit" {
            let _ = out_tx.send(Some(BridgeMessage::Response {
                id: req.id,
                ok: true,
                result: Some(Value::Null),
                error: None,
            }));
            break;
        }
        dispatch_ipc(&webview, req, out_tx.clone());
    }

    // 显式关闭写线程并回收后台任务，确保进程快速有序退出。
    let _ = out_tx.send(None);
    let _ = writer_handle.join();
    rt.shutdown_background();
    std::process::exit(0);
}
