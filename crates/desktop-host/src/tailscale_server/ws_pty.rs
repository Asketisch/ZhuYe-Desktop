//! Tailscale P2P 交互终端 WebSocket 端点（`/v1/ws/pty`）。
//!
//! 跨 macOS / Linux / Windows 复用 `portable-pty` 原生伪终端，作用域锁定在来访请求
//! 指定的本地工作区目录；仅在 `share_workspaces && allow_remote_write` 同时启用时放行。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;

use futures_util::{SinkExt, StreamExt};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

use crate::domain::codec::{base64_decode, base64_encode};
use crate::state::MinimalAgent;

/// 下行 / 上行 WebSocket PTY 控制帧。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsPtyFrame {
    /// 客户端写入终端标准输入（Base64 编码字节流，避免二进制/控制码损毁）。
    Input { data_b64: String },
    /// 客户端请求调整终端窗口行列大小。
    Resize { cols: u16, rows: u16 },
    /// 服务端推送终端标准输出（Base64 编码字节流）。
    Output { data_b64: String },
    /// 服务端通知子进程退出。
    Exit { code: Option<i32> },
    /// 服务端错误通知。
    Error { msg: String },
}

fn resolve_pty_shell() -> String {
    #[cfg(windows)]
    {
        if std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths)
                    .map(|dir| dir.join("pwsh.exe"))
                    .any(|p| p.is_file())
            })
            .unwrap_or(false)
        {
            return "pwsh.exe".to_string();
        }
        "powershell.exe".to_string()
    }
    #[cfg(not(windows))]
    {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}

/// 驱动一条基于 WebSocket 的远程交互式 PTY 会话。
pub(crate) async fn handle_ws_pty(
    mut ws: WebSocketStream<TcpStream>,
    agent: MinimalAgent,
    query: HashMap<String, String>,
) {
    let cfg = agent.remote_config();
    if !cfg.share_workspaces || !cfg.allow_remote_write {
        let frame = WsPtyFrame::Error {
            msg: "remote PTY disabled (requires share_workspaces && allow_remote_write)".into(),
        };
        if let Ok(json) = serde_json::to_string(&frame) {
            let _ = ws.send(Message::Text(json.into())).await;
        }
        let _ = ws.close(None).await;
        return;
    }

    let cwd_raw = query.get("workspace").map(String::as_str).unwrap_or("");
    let cwd = match std::fs::canonicalize(PathBuf::from(cwd_raw)) {
        Ok(p) if p.is_dir() => p,
        _ => {
            let frame = WsPtyFrame::Error {
                msg: format!("workspace directory not found: {cwd_raw}"),
            };
            if let Ok(json) = serde_json::to_string(&frame) {
                let _ = ws.send(Message::Text(json.into())).await;
            }
            let _ = ws.close(None).await;
            return;
        }
    };

    let cols = query
        .get("cols")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(80)
        .max(10);
    let rows = query
        .get("rows")
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(24)
        .max(4);

    let sys = native_pty_system();
    let pair = match sys.openpty(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }) {
        Ok(p) => p,
        Err(e) => {
            let frame = WsPtyFrame::Error {
                msg: format!("openpty failed: {e}"),
            };
            if let Ok(json) = serde_json::to_string(&frame) {
                let _ = ws.send(Message::Text(json.into())).await;
            }
            return;
        }
    };

    let mut cmd = CommandBuilder::new(resolve_pty_shell());
    cmd.cwd(&cwd);
    let mut child = match pair.slave.spawn_command(cmd) {
        Ok(c) => c,
        Err(e) => {
            let frame = WsPtyFrame::Error {
                msg: format!("spawn shell failed: {e}"),
            };
            if let Ok(json) = serde_json::to_string(&frame) {
                let _ = ws.send(Message::Text(json.into())).await;
            }
            return;
        }
    };
    drop(pair.slave);

    let master = pair.master;
    let mut reader = match master.try_clone_reader() {
        Ok(r) => r,
        Err(e) => {
            let _ = child.kill();
            let frame = WsPtyFrame::Error {
                msg: format!("clone pty reader: {e}"),
            };
            if let Ok(json) = serde_json::to_string(&frame) {
                let _ = ws.send(Message::Text(json.into())).await;
            }
            return;
        }
    };
    let mut writer = match master.take_writer() {
        Ok(w) => w,
        Err(e) => {
            let _ = child.kill();
            let frame = WsPtyFrame::Error {
                msg: format!("take pty writer: {e}"),
            };
            if let Ok(json) = serde_json::to_string(&frame) {
                let _ = ws.send(Message::Text(json.into())).await;
            }
            return;
        }
    };

    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<WsPtyFrame>(128);
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let data_b64 = base64_encode(&buf[..n]);
            if out_tx
                .blocking_send(WsPtyFrame::Output { data_b64 })
                .is_err()
            {
                break;
            }
        }
        let code = child.wait().ok().map(|status| status.exit_code() as i32);
        let _ = out_tx.blocking_send(WsPtyFrame::Exit { code });
    });

    let (mut ws_sink, mut ws_stream) = ws.split();
    loop {
        tokio::select! {
            Some(frame) = out_rx.recv() => {
                let is_exit = matches!(frame, WsPtyFrame::Exit { .. });
                if let Ok(text) = serde_json::to_string(&frame)
                    && ws_sink.send(Message::Text(text.into())).await.is_err()
                {
                    break;
                }
                if is_exit {
                    break;
                }
            }
            msg = ws_stream.next() => {
                match msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(frame) = serde_json::from_str::<WsPtyFrame>(&txt) {
                            match frame {
                                WsPtyFrame::Input { data_b64 } => {
                                    if let Some(bytes) = base64_decode(&data_b64) {
                                        let _ = writer.write_all(&bytes);
                                        let _ = writer.flush();
                                    }
                                }
                                WsPtyFrame::Resize { cols, rows } => {
                                    let _ = master.resize(PtySize {
                                        rows: rows.max(1),
                                        cols: cols.max(1),
                                        pixel_width: 0,
                                        pixel_height: 0,
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Binary(bytes))) => {
                        let _ = writer.write_all(&bytes);
                        let _ = writer.flush();
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }
}
