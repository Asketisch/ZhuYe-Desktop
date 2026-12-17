//! `tailscale_server` HTTP + WebSocket 端到端集成单测。

use std::path::PathBuf;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use zhuye_protocol::{Event, EventMsg, Op, Submission, ThreadId};

use super::ws_pty::WsPtyFrame;
use super::*;
use crate::domain::codec::{base64_decode, base64_encode};
use crate::state::{MinimalAgent, RemoteConfig};

#[tokio::test]
async fn identity_workspaces_and_fs_routes_enforce_permissions_and_sandbox() {
    let ws = tempfile::tempdir().expect("temp workspace");
    std::fs::create_dir_all(ws.path().join("src")).unwrap();
    std::fs::write(ws.path().join("src/hello.rs"), "pub fn hi() {}\n").unwrap();

    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(ws.path().to_path_buf());
    agent.set_remote_config(RemoteConfig {
        auth_token: Some("topsecret".into()),
        share_workspaces: true,
        allow_remote_write: false,
        ..RemoteConfig::default()
    });

    let (port, stop_tx) = start_with_options(agent.clone(), 0, Some("topsecret".into()), false)
        .await
        .expect("start server");
    let base = format!("http://127.0.0.1:{port}");
    let client = reqwest::Client::new();

    // 1. `/v1/identity` 返回节点档案。
    let ident: serde_json::Value = client
        .get(format!("{base}/v1/identity"))
        .bearer_auth("topsecret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ident["share_workspaces"], true);
    assert_eq!(ident["allow_remote_write"], false);
    assert_eq!(ident["server_port"], port);

    // 2. `/v1/workspaces` 包含当前工作区，且 `/v1/fs/browse` 可浏览子目录。
    let ws_list: serde_json::Value = client
        .get(format!("{base}/v1/workspaces"))
        .bearer_auth("topsecret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        ws_list
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["path"] == ws.path().display().to_string()),
        "shared workspaces should include active workspace: {ws_list}"
    );

    let browse: serde_json::Value = client
        .get(format!(
            "{base}/v1/fs/browse?path={}",
            ws.path().display()
        ))
        .bearer_auth("topsecret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        browse["dirs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "src")
    );

    // 3. 只读端点正常，写端点在 allow_remote_write=false 时返回 403。
    let read_res = client
        .post(format!("{base}/v1/fs/read"))
        .bearer_auth("topsecret")
        .json(&serde_json::json!({
            "workspace": ws.path().display().to_string(),
            "path": "src/hello.rs"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(read_res.status(), 200);
    let body: serde_json::Value = read_res.json().await.unwrap();
    assert_eq!(body["content"], "pub fn hi() {}\n");

    let write_denied = client
        .post(format!("{base}/v1/fs/write"))
        .bearer_auth("topsecret")
        .json(&serde_json::json!({
            "workspace": ws.path().display().to_string(),
            "path": "src/hello.rs",
            "content": "hacked"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(write_denied.status(), 403);

    // 4. 开启 allow_remote_write 后写回成功，但 `..` 路径逃逸仍被拒绝。
    let mut cfg = agent.remote_config();
    cfg.allow_remote_write = true;
    agent.set_remote_config(cfg);

    let write_ok = client
        .post(format!("{base}/v1/fs/write"))
        .bearer_auth("topsecret")
        .json(&serde_json::json!({
            "workspace": ws.path().display().to_string(),
            "path": "src/hello.rs",
            "content": "pub fn updated() {}\n"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(write_ok.status(), 200);
    assert_eq!(
        std::fs::read_to_string(ws.path().join("src/hello.rs")).unwrap(),
        "pub fn updated() {}\n"
    );

    let escape = client
        .post(format!("{base}/v1/fs/read"))
        .bearer_auth("topsecret")
        .json(&serde_json::json!({
            "workspace": ws.path().display().to_string(),
            "path": "../outside.txt"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(escape.status(), 400);

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ws_session_handshakes_without_mutating_host_foreground_workspace() {
    let fg_ws = tempfile::tempdir().expect("fg workspace");
    let shared_ws = tempfile::tempdir().expect("shared workspace");

    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(fg_ws.path().to_path_buf());
    let fg_before: PathBuf = agent.workspace();

    let (port, stop_tx) = start_with_options(agent.clone(), 0, Some("ws-token".into()), false)
        .await
        .expect("start");
    let sid = ThreadId::new();
    let url = format!(
        "ws://127.0.0.1:{port}/v1/ws/session?workspace={}&session_id={}&token=ws-token",
        shared_ws.path().display(),
        sid
    );
    let (mut ws, _) = connect_async(&url).await.expect("connect ws session");

    let msg1 = ws.next().await.unwrap().unwrap().into_text().unwrap();
    let ev1: Event = serde_json::from_str(&msg1).unwrap();
    assert!(matches!(ev1.msg, EventMsg::PluginsConfigured(_)));

    let msg2 = ws.next().await.unwrap().unwrap().into_text().unwrap();
    let ev2: Event = serde_json::from_str(&msg2).unwrap();
    assert!(matches!(
        ev2.msg,
        EventMsg::SessionConfigured(ref sc) if sc.session_id == sid
    ));

    // 发送 Shutdown 验证上行提交闭环，并确认对端本机前台工作区毫发无损。
    let sub = Submission::with_id("sub-1", Op::Shutdown);
    ws.send(Message::Text(serde_json::to_string(&sub).unwrap().into()))
        .await
        .unwrap();
    assert_eq!(agent.workspace(), fg_before);

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ws_pty_executes_command_in_requested_workspace() {
    let ws = tempfile::tempdir().expect("pty ws");
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(ws.path().to_path_buf());

    let (port, stop_tx) = start_with_options(agent, 0, Some("pty-tok".into()), false)
        .await
        .expect("start");
    let url = format!(
        "ws://127.0.0.1:{port}/v1/ws/pty?workspace={}&token=pty-tok",
        ws.path().display()
    );
    let (mut ws_stream, _) = connect_async(&url).await.expect("connect pty ws");
    let cmd_b64 = base64_encode(b"echo P2P_PTY_OK; exit\n");
    let req = serde_json::to_string(&WsPtyFrame::Input { data_b64: cmd_b64 }).unwrap();
    ws_stream.send(Message::Text(req.into())).await.unwrap();

    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let Ok(Some(Ok(msg))) =
            tokio::time::timeout(std::time::Duration::from_secs(2), ws_stream.next()).await
        else {
            break;
        };
        if let Message::Text(txt) = msg
            && let Ok(frame) = serde_json::from_str::<WsPtyFrame>(&txt)
        {
            match frame {
                WsPtyFrame::Output { data_b64 } => {
                    if let Some(bytes) = base64_decode(&data_b64) {
                        collected.push_str(&String::from_utf8_lossy(&bytes));
                        if collected.contains("P2P_PTY_OK") {
                            break;
                        }
                    }
                }
                WsPtyFrame::Exit { .. } => break,
                _ => {}
            }
        }
    }
    assert!(
        collected.contains("P2P_PTY_OK"),
        "expected P2P_PTY_OK in PTY output, got: {collected:?}"
    );
    let _ = stop_tx.send(true);
}
