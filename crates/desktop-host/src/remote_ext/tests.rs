//! `remote_ext` 集成单元与门禁测试：验证默认未启用零端口、启用后 P2P/SSH 反向代理与空格路径保留。

use super::*;
use crate::state::MinimalAgent;

#[tokio::test]
async fn disabled_extension_stays_zero_port_and_refuses_sidecar_calls() {
    let agent = MinimalAgent::new_empty_isolated();
    assert!(!is_remote_extension_enabled(&agent));
    assert!(!is_remote_extension_ready(&agent));
    assert_eq!(status_server_port(&agent), None);

    let err = call_sidecar(&agent, SidecarRequest::TailscaleDetect)
        .await
        .expect_err("uninstalled/disabled extension must refuse sidecar calls");
    assert!(err.msg.contains("Remote Connect"));
}

#[tokio::test]
async fn shared_local_workspaces_filters_missing_dirs_and_preserves_spaced_paths() {
    let agent = MinimalAgent::new_empty_isolated();
    let root = tempfile::tempdir().unwrap();
    let spaced_dir = root.path().join("project with trailing ");
    std::fs::create_dir_all(&spaced_dir).unwrap();
    let deleted_dir = root.path().join("ghost-deleted-dir");

    agent
        .inner
        .host_workspace
        .record_workspace_used(&spaced_dir, true);
    agent
        .inner
        .host_workspace
        .record_workspace_used(&deleted_dir, true);

    let shared = local_http_rpc::collect_shared_local_workspaces(&agent);
    assert!(
        shared
            .iter()
            .any(|e| std::path::Path::new(&e.path) == spaced_dir.as_path()),
        "真实存在的含空格路径目录应暴露给同账户对端"
    );
    assert!(
        !shared
            .iter()
            .any(|e| std::path::Path::new(&e.path) == deleted_dir.as_path()),
        "已删除或不存在的目录禁止广告给对端"
    );

    let resolved = local_http_rpc::resolve_exact_existing_dir(&spaced_dir.display().to_string())
        .expect("应原样解析含合法尾空格的真实目录");
    assert_eq!(std::fs::canonicalize(&spaced_dir).unwrap(), resolved);
}

#[test]
fn live_preview_caps_text_tracks_tools_and_clears_on_turn_complete() {
    use zhuye_protocol::{
        AgentMessageDelta, Event, EventMsg, ThreadId, TokenUsage, ToolCallBeginEvent,
        ToolCallEndEvent, ToolOutput, TurnCompleteEvent, TurnId, TurnStatus,
    };
    let sid = ThreadId::new();
    let mut map = std::collections::HashMap::new();
    let big = "中".repeat(30_000);
    live_preview::observe_preview_event(
        &mut map,
        sid,
        &Event::new(
            "s1",
            EventMsg::AgentMessageDelta(AgentMessageDelta { delta: big }),
        ),
    );
    let slot = map.get(&sid).expect("preview created");
    assert!(slot.assistant_text.len() <= 64 * 1024);
    assert!(std::str::from_utf8(slot.assistant_text.as_bytes()).is_ok());

    live_preview::observe_preview_event(
        &mut map,
        sid,
        &Event::new(
            "s1",
            EventMsg::ToolCallBegin(ToolCallBeginEvent {
                call_id: "c1".into(),
                tool_name: "bash".into(),
                args: serde_json::json!({}),
                child_id: None,
            }),
        ),
    );
    live_preview::observe_preview_event(
        &mut map,
        sid,
        &Event::new(
            "s1",
            EventMsg::ToolCallEnd(ToolCallEndEvent {
                call_id: "c1".into(),
                output: ToolOutput {
                    content: vec![],
                    is_error: false,
                    metadata: serde_json::json!({}),
                    elapsed_ms: 12,
                },
                is_error: false,
                elapsed_ms: 12,
                child_id: None,
                args: None,
                tool_name: None,
            }),
        ),
    );
    assert!(map[&sid].tool_calls[0].done);

    live_preview::observe_preview_event(
        &mut map,
        sid,
        &Event::new(
            "s1",
            EventMsg::TurnComplete(TurnCompleteEvent {
                turn_id: TurnId::new(),
                usage: TokenUsage::default(),
                status: TurnStatus::Success,
                has_pending_continuation: false,
            }),
        ),
    );
    assert!(!map.contains_key(&sid));
}

#[tokio::test]
async fn live_attached_stream_refuses_shutdown_and_keeps_host_thread_alive() {
    use zhuye_protocol::{Op, Submission, ThreadId};
    let agent = MinimalAgent::new_empty_isolated();
    let sid = ThreadId::new();
    let thread = crate::state::construct::hosted::construct_hosted_thread(
        &agent,
        agent.workspace(),
        sid,
        Vec::new(),
        None,
    )
    .expect("construct thread");
    agent
        .inner
        .sessions
        .bind_foreground_for_test(sid, thread.clone());
    let mut scoped_rx = agent.inner.sessions.subscribe_scoped_events();

    let pool = hosted_pool::HostedSessionPool::new();
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    let (opened_sid, _, _) = pool
        .open_stream(&agent, &tx, 42, "", Some(&sid.to_string()))
        .await
        .expect("attach live thread without workspace path");
    assert_eq!(opened_sid, sid.to_string());

    let err = pool
        .submit_stream(&agent, &tx, 42, Submission::with_id("sd-1", Op::Shutdown))
        .await
        .expect_err("live session must refuse remote Shutdown");
    assert!(err.contains("禁止"));

    let _ = pool
        .submit_stream(
            &agent,
            &tx,
            42,
            Submission::with_id("mob-u1", Op::user_input_text("hello from phone")),
        )
        .await;
    let mut saw_echo = false;
    while let Ok(env) = scoped_rx.try_recv() {
        if let zhuye_protocol::EventMsg::Custom(ev) = env.event.msg
            && ev.kind == "zhuye.remote_user_input"
            && ev.payload["text"] == "hello from phone"
        {
            saw_echo = true;
            break;
        }
    }
    assert!(
        saw_echo,
        "expected zhuye.remote_user_input echo on scoped_tx"
    );

    pool.close_stream(42).await;
    assert!(
        !thread.cancel_token().is_cancelled(),
        "closing mobile stream must NOT cancel live Desktop thread"
    );
    assert_eq!(agent.bound_session_id(), Some(sid));
}
