//! MCP elicitation 转发器的 TTL 兜底与回执路由测试。
//!
//! 覆盖 `spawn_mcp_lifecycle_forwarder` 的 Elicitation 分支:无人应答按 TTL
//! 了结、及时回执不被覆盖、无订阅者立即了结;以及「等待表同表」不变量 ——
//! 宿主回执经真实 `AgentThread` 提交环路路由回转发器登记的 waiter。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::{broadcast, mpsc, oneshot};
use zhuye_mcp::McpLifecycleEvent;
use zhuye_protocol::{
    EventMsg, McpElicitationEvent, McpElicitationField, McpElicitationFieldKind,
    McpElicitationKind, McpElicitationResponse,
};
use zhuye_tools::McpElicitationWaiters;

use super::{McpLifecycleDeps, spawn_mcp_lifecycle_forwarder};
use crate::state::MinimalAgent;

/// 转发器的兜底死线:足够长以区分「立即」与「到期」,足够短让用例快速返回。
const TTL: Duration = Duration::from_millis(60);
/// 用例内任何等待的上限;需要「永远不发生」的场景把 TTL 设得远大于它。
const LIMIT: Duration = Duration::from_secs(5);

fn event(request_id: &str) -> McpElicitationEvent {
    McpElicitationEvent {
        request_id: request_id.into(),
        server: "fsx".into(),
        message: "请补充".into(),
        kind: McpElicitationKind::Form {
            fields: vec![McpElicitationField {
                name: "repo".into(),
                title: Some("仓库".into()),
                description: None,
                required: true,
                kind: McpElicitationFieldKind::Text { secret: false },
            }],
        },
    }
}

struct Harness {
    tx: mpsc::Sender<McpLifecycleEvent>,
    session_rx: Option<broadcast::Receiver<zhuye_protocol::Event>>,
    waiters: McpElicitationWaiters,
}

/// 起一个带短 TTL 的转发器;`subscribed = false` 模拟前端窗口尚未订阅的时序。
fn harness(subscribed: bool) -> Harness {
    let (tx, rx) = mpsc::channel(8);
    let (session_tx, _) = broadcast::channel(16);
    let session_rx = subscribed.then(|| session_tx.subscribe());
    let waiters: McpElicitationWaiters = Arc::new(Mutex::new(HashMap::new()));
    spawn_mcp_lifecycle_forwarder(
        rx,
        session_tx,
        McpLifecycleDeps {
            elicitations: waiters.clone(),
            tools: None,
            elicitation_ttl: TTL,
        },
    );
    Harness {
        tx,
        session_rx,
        waiters,
    }
}

/// 发一条请求,返回接收引擎回执的 oneshot。
async fn request(
    tx: &mpsc::Sender<McpLifecycleEvent>,
    id: &str,
) -> oneshot::Receiver<McpElicitationResponse> {
    let (respond, replied) = oneshot::channel();
    tx.send(McpLifecycleEvent::Elicitation {
        event: event(id),
        respond,
    })
    .await
    .unwrap();
    replied
}

async fn recv(replied: oneshot::Receiver<McpElicitationResponse>) -> McpElicitationResponse {
    tokio::time::timeout(LIMIT, replied)
        .await
        .expect("应在了结之前收到回执")
        .expect("waiter 未被丢弃")
}

/// 无人应答的请求在 TTL 到期后按 cancel 了结,等待表同步摘除。
#[tokio::test]
async fn unanswered_elicitation_cancels_after_ttl() {
    let Harness {
        tx,
        mut session_rx,
        waiters,
    } = harness(true);
    let mut replied = request(&tx, "req-ttl").await;
    let ev = session_rx.as_mut().unwrap().recv().await.unwrap();
    assert!(matches!(
        ev.msg,
        EventMsg::McpElicitation(ref ev) if ev.request_id == "req-ttl"
    ));
    assert!(
        waiters.lock().contains_key("req-ttl"),
        "事件已发出:waiter 必须先于事件登记"
    );

    // 死线之前不得了结:请求要给宿主留出应答窗口。
    assert!(
        tokio::time::timeout(TTL / 3, &mut replied).await.is_err(),
        "TTL 到期前不应回执"
    );
    let response = recv(replied).await;
    assert_eq!(response.action, "cancel");
    assert!(response.content.is_none());
    assert!(waiters.lock().is_empty());
}

/// TTL 之前宿主已回执:裁决原样送达,TTL 任务到期后不动等待表。
#[tokio::test]
async fn timely_host_reply_is_not_overridden_by_ttl() {
    let Harness {
        tx,
        mut session_rx,
        waiters,
    } = harness(true);
    let replied = request(&tx, "req-early").await;
    // 收到事件即说明转发器已处理该请求(waiter 先于事件登记)。
    session_rx.as_mut().unwrap().recv().await.unwrap();
    // 与 `zhuye-core` 的 `handle_mcp_elicitation_response` 同款:按 id 摘下
    // waiter 并送达。
    let waiter = waiters.lock().remove("req-early").expect("waiter 已登记");
    let content = serde_json::json!({ "repo": "zhuYe" });
    waiter
        .send(McpElicitationResponse {
            id: "req-early".into(),
            action: "accept".into(),
            content: Some(content.clone()),
        })
        .unwrap();

    let response = recv(replied).await;
    assert_eq!(response.action, "accept");
    assert_eq!(response.content, Some(content));
    tokio::time::sleep(TTL * 2).await;
    assert!(waiters.lock().is_empty(), "到期后等待表不得残留");
}

/// 事件通道已无订阅者(会话退出 / 前端窗口重载):立即 cancel 不等 TTL;
/// 转发器不随订阅者断开而退出,订阅者回来后新请求照常转发。
#[tokio::test]
async fn unsubscribed_elicitation_cancels_immediately_and_forwarder_keeps_running() {
    let (tx, rx) = mpsc::channel(8);
    let (session_tx, _) = broadcast::channel(16);
    let waiters: McpElicitationWaiters = Arc::new(Mutex::new(HashMap::new()));
    // TTL 远大于 `recv` 的等待上限:只有立即了结才可能在上限内返回。
    spawn_mcp_lifecycle_forwarder(
        rx,
        session_tx.clone(),
        McpLifecycleDeps {
            elicitations: waiters.clone(),
            tools: None,
            elicitation_ttl: Duration::from_secs(3600),
        },
    );
    let replied = request(&tx, "req-gone").await;
    let response = recv(replied).await;
    assert_eq!(response.action, "cancel");
    assert!(response.content.is_none());
    assert!(waiters.lock().is_empty());

    let mut session_rx = session_tx.subscribe();
    let replied = request(&tx, "req-back").await;
    let ev = session_rx.recv().await.unwrap();
    assert!(matches!(
        ev.msg,
        EventMsg::McpElicitation(ref ev) if ev.request_id == "req-back"
    ));
    assert!(waiters.lock().contains_key("req-back"));
    waiters
        .lock()
        .remove("req-back")
        .unwrap()
        .send(McpElicitationResponse {
            id: "req-back".into(),
            action: "decline".into(),
            content: None,
        })
        .unwrap();
    assert_eq!(recv(replied).await.action, "decline");
}

/// 等待表同表不变量:转发器登记的 waiter 与线程审批上下文是同一张 —— 宿主
/// 回执经 `services::agent::mcp_elicitation_response` → 真实 `AgentThread`
/// 提交环路 → `Op::McpElicitationResponse` 处理器,内容原样回到 waiter。
#[tokio::test]
async fn host_reply_reaches_forwarder_waiter_through_real_thread() {
    let agent = MinimalAgent::new_empty_isolated();
    let workspace = tempfile::tempdir().unwrap();
    agent.set_workspace(workspace.path().to_path_buf());
    agent.install_agent_thread().await;

    let (tx, rx) = mpsc::channel(8);
    let (session_tx, mut session_rx) = broadcast::channel(16);
    spawn_mcp_lifecycle_forwarder(
        rx,
        session_tx,
        McpLifecycleDeps {
            elicitations: agent.inner.mcp_elicitations.lock().clone(),
            tools: None,
            elicitation_ttl: LIMIT,
        },
    );
    let replied = request(&tx, "req-route").await;
    let ev = session_rx.recv().await.unwrap();
    assert!(matches!(
        ev.msg,
        EventMsg::McpElicitation(ref ev) if ev.request_id == "req-route"
    ));

    let content = serde_json::json!({ "repo": "zhuYe" });
    crate::services::agent::mcp_elicitation_response(
        &agent,
        "req-route".into(),
        "accept".into(),
        Some(content.clone()),
    )
    .await
    .expect("回执提交成功");

    assert_eq!(
        recv(replied).await,
        McpElicitationResponse {
            id: "req-route".into(),
            action: "accept".into(),
            content: Some(content),
        }
    );
}
