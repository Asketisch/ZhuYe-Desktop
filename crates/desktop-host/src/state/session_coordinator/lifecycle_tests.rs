//! 前/后台事件分流、录制排他闸门与后台会话停用退场测试。

use std::sync::Arc;

use async_trait::async_trait;
use zhuye_protocol::{
    Event, EventMsg, RolloutError, RolloutRecord, RolloutRecorder, SessionInfo, ThreadId, TurnId,
};

use super::SessionCoordinator;
use super::background::{route_event, track_running};
use super::recorder_guard::GuardedRecorder;
use crate::state::MinimalAgent;

fn event() -> Event {
    Event::new("test", EventMsg::ShutdownComplete)
}

#[tokio::test]
async fn background_thread_events_route_to_background_channel() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let old_sid = ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, old_sid, vec![], None)
        .unwrap();
    let old = agent.sessions().current_thread().unwrap();
    let mut foreground = agent.sessions().subscribe_session();
    let mut background = agent.sessions().subscribe_background();

    route_event(&agent.inner.sessions, &old, Some(old_sid), event());
    assert!(foreground.try_recv().is_ok());

    agent
        .sessions()
        .rebind(&agent, ThreadId::new(), vec![], None)
        .unwrap();
    while foreground.try_recv().is_ok() {}
    assert!(!old.cancel_token().is_cancelled(), "降级线程不得被 cancel");

    route_event(&agent.inner.sessions, &old, Some(old_sid), event());
    assert!(foreground.try_recv().is_err());
    let (bg_sid, _bg_event) = background.try_recv().expect("后台通道必须收到事件");
    assert_eq!(bg_sid, old_sid);

    route_event(&agent.inner.sessions, &old, None, event());
    assert!(background.try_recv().is_err());

    agent
        .sessions()
        .rebind(&agent, old_sid, vec![], None)
        .unwrap();
    let current = agent.sessions().current_thread().unwrap();
    assert!(
        Arc::ptr_eq(&current, &old),
        "bind 回后台会话必须 promote 同一线程"
    );
    route_event(&agent.inner.sessions, &old, Some(old_sid), event());
    assert!(foreground.try_recv().is_ok());
}

#[tokio::test]
async fn background_running_tracks_turn_lifecycle() {
    use zhuye_protocol::{TurnId, TurnStartedEvent};
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    let coord: &SessionCoordinator = agent.sessions();
    track_running(
        coord,
        Some(sid),
        &Event::new(
            "",
            EventMsg::TurnStarted(TurnStartedEvent {
                turn_id: TurnId::new(),
                user_message_id: None,
            }),
        ),
    );
    assert!(coord.bg_state.lock().running.contains(&sid));
    track_running(
        coord,
        Some(sid),
        &Event::new(
            "",
            EventMsg::TurnAborted(zhuye_protocol::TurnAbortedEvent {
                turn_id: TurnId::new(),
                reason: zhuye_protocol::AbortReason::Shutdown,
            }),
        ),
    );
    assert!(!coord.bg_state.lock().running.contains(&sid));
}

#[derive(Debug)]
struct BlockingRecorder {
    started: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl RolloutRecorder for BlockingRecorder {
    async fn record(&self, _: RolloutRecord) -> Result<(), RolloutError> {
        self.started.notify_one();
        self.release.notified().await;
        Ok(())
    }
    async fn replay(&self, _: ThreadId) -> Result<Vec<RolloutRecord>, RolloutError> {
        Ok(vec![])
    }
    async fn list_sessions(&self) -> Result<Vec<SessionInfo>, RolloutError> {
        Ok(vec![])
    }
    async fn truncate_after(&self, _: Option<&TurnId>) -> Result<usize, RolloutError> {
        Ok(0)
    }
}

#[tokio::test]
async fn deletion_waits_for_existing_writes_and_closes_all_shared_recorders() {
    let agent = MinimalAgent::new_empty_isolated();
    let id = ThreadId::new();
    let first = agent.sessions().gate_for(id);
    let second = agent.sessions().gate_for(id);
    assert!(Arc::ptr_eq(&first, &second));
    let recorder = GuardedRecorder::new(zhuye_protocol::NullRecorder, second);
    let write_in_progress = first.acquire().await.unwrap();
    let deleting = {
        let agent = agent.clone();
        tokio::spawn(async move { agent.sessions().deactivate_session(&agent, id).await })
    };
    tokio::task::yield_now().await;
    assert!(!deleting.is_finished());
    drop(write_in_progress);
    deleting.await.unwrap();
    assert!(first.acquire().await.is_err());
    assert!(recorder.truncate_after(None).await.is_err());
    let record = RolloutRecord::SessionMeta {
        session_id: id,
        model: "test".into(),
        parent_session_id: None,
        started_at: chrono::Utc::now(),
        workspace: None,
    };
    assert!(recorder.record(record).await.is_err());
    assert!(!Arc::ptr_eq(&first, &agent.sessions().gate_for(id)));
}

#[tokio::test]
async fn deletion_waits_for_the_underlying_record_call() {
    let agent = MinimalAgent::new_empty_isolated();
    let id = ThreadId::new();
    let gate = agent.sessions().gate_for(id);
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let recorder = Arc::new(GuardedRecorder::new(
        BlockingRecorder {
            started: started.clone(),
            release: release.clone(),
        },
        gate,
    ));
    let writer = {
        let recorder = recorder.clone();
        tokio::spawn(async move {
            recorder
                .record(RolloutRecord::SessionMeta {
                    session_id: id,
                    model: "test".into(),
                    parent_session_id: None,
                    started_at: chrono::Utc::now(),
                    workspace: None,
                })
                .await
        })
    };
    started.notified().await;
    let deleting = {
        let agent = agent.clone();
        tokio::spawn(async move { agent.sessions().deactivate_session(&agent, id).await })
    };
    tokio::task::yield_now().await;
    assert!(!deleting.is_finished());
    release.notify_one();
    writer.await.unwrap().unwrap();
    deleting.await.unwrap();
    assert!(recorder.truncate_after(None).await.is_err());
}

#[tokio::test]
async fn deactivate_session_cancels_and_removes_background_thread() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let mut bg_rx = agent.subscribe_background();

    let sid_a = ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, sid_a, vec![], None)
        .unwrap();
    let thread_a = agent.sessions().current_thread().unwrap();
    agent.sessions().bg_state.lock().active_turns.insert(sid_a);

    // 切到 B：A 降级至后台保活表，并保持未取消的活跃标志。
    let sid_b = ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, sid_b, vec![], None)
        .unwrap();
    assert!(!thread_a.cancel_token().is_cancelled());
    assert!(agent.live_background_session_ids().contains(&sid_a));

    // 删除/归档已退居后台的 A：必须取消线程、清除后台表与活跃标记、并通知前端退场。
    {
        let _transition = agent.lock_session_transition().await;
        agent.sessions().deactivate_session(&agent, sid_a).await;
    }
    assert!(
        thread_a.cancel_token().is_cancelled(),
        "停用后台会话必须取消其滞留线程"
    );
    {
        let st = agent.sessions().bg_state.lock();
        assert!(
            !st.threads.iter().any(|(s, _)| *s == sid_a),
            "停用后台会话必须从后台表摘除"
        );
        assert!(!st.running.contains(&sid_a));
        assert!(!st.active_turns.contains(&sid_a));
    }
    assert!(!agent.live_background_session_ids().contains(&sid_a));

    let (ev_sid, ev) = bg_rx
        .try_recv()
        .expect("停用后台会话必须发送合成 ShutdownComplete");
    assert_eq!(ev_sid, sid_a);
    assert!(matches!(ev.msg, EventMsg::ShutdownComplete));

    // 后续再次切回 A，应新建线程而非复用已停用的僵尸线程。
    agent
        .sessions()
        .rebind(&agent, sid_a, vec![], None)
        .unwrap();
    let current = agent.sessions().current_thread().unwrap();
    assert!(!Arc::ptr_eq(&current, &thread_a));
}

#[tokio::test]
async fn set_workspace_unbinds_demotes_active_session_and_preserves_scoped_fifo() {
    let ws_a = tempfile::tempdir().expect("ws_a");
    let ws_x = tempfile::tempdir().expect("ws_x");
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_workspace(ws_a.path().to_path_buf());
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;

    let mut scoped_rx = agent.subscribe_scoped_events();
    let mut fg_rx = agent.subscribe_session();
    let mut bg_rx = agent.subscribe_background();

    let sid_a = ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, sid_a, vec![], None)
        .unwrap();
    let thread_a = agent.sessions().current_thread().unwrap();

    // 切工作区前，A 的事件携带 sid_a 进入统一作用域通道并走兼容前台通道。
    agent.sessions().route_event(
        &thread_a,
        Some(sid_a),
        Event::new(
            "t1",
            EventMsg::AgentMessageDelta(zhuye_protocol::event_msg::AgentMessageDelta {
                delta: "before-switch".into(),
            }),
        ),
    );

    // 模拟用户打开新目录 X：必须无损降级会话 A 并重建基于 X 的未绑定占位线程。
    crate::services::workspaces::set_workspace(&agent, ws_x.path().display().to_string(), None)
        .await
        .expect("set_workspace should succeed");

    assert_eq!(
        agent.bound_session_id(),
        None,
        "切换工作区后必须解除前台会话绑定"
    );
    assert!(
        crate::workspace::same_path(&agent.workspace(), ws_x.path()),
        "宿主机工作区必须已切到新目录 X"
    );
    let placeholder = agent
        .sessions()
        .current_thread()
        .expect("placeholder thread");
    assert!(
        !Arc::ptr_eq(&placeholder, &thread_a),
        "切换目录后必须构建指向新目录的占位线程"
    );
    assert!(
        !thread_a.cancel_token().is_cancelled(),
        "切目录降级旧会话 A 不得取消其正在进行的任务"
    );
    assert!(
        agent
            .sessions()
            .bg_state
            .lock()
            .threads
            .iter()
            .any(|(s, _)| *s == sid_a),
        "原会话 A 必须已进入后台保活表"
    );

    // 切换目录后，线程 A 后续流式产出只能进后台与带 Some(sid_a) 的统一通道，不得再进旧 fg_rx。
    agent.sessions().route_event(
        &thread_a,
        Some(sid_a),
        Event::new(
            "t1",
            EventMsg::AgentMessageDelta(zhuye_protocol::event_msg::AgentMessageDelta {
                delta: "after-switch".into(),
            }),
        ),
    );

    let mut scoped_deltas = Vec::new();
    while let Ok(scoped) = scoped_rx.try_recv() {
        if let EventMsg::AgentMessageDelta(d) = scoped.event.msg {
            scoped_deltas.push((scoped.session_id.map(|s| s.to_string()), d.delta));
        }
    }
    let sid_str = sid_a.to_string();
    assert_eq!(
        scoped_deltas,
        vec![
            (Some(sid_str.clone()), "before-switch".to_string()),
            (Some(sid_str), "after-switch".to_string()),
        ],
        "统一作用域通道必须以严格 FIFO 保留切换前后的会话归属标识"
    );

    let mut fg_deltas = Vec::new();
    while let Ok(ev) = fg_rx.try_recv() {
        if let EventMsg::AgentMessageDelta(d) = ev.msg {
            fg_deltas.push(d.delta);
        }
    }
    assert_eq!(fg_deltas, vec!["before-switch".to_string()]);

    let (bg_sid, bg_ev) = bg_rx.try_recv().expect("切换后 A 的事件必须进入后台通道");
    assert_eq!(bg_sid, sid_a);
    assert!(matches!(
        bg_ev.msg,
        EventMsg::AgentMessageDelta(d) if d.delta == "after-switch"
    ));
}

#[tokio::test]
async fn remote_event_carries_session_scope_across_workspace_clear() {
    let agent = MinimalAgent::new_empty_isolated();
    let mut scoped_rx = agent.subscribe_scoped_events();
    let sid_r = ThreadId::new();
    let sid_r_str = sid_r.to_string();
    agent
        .sessions()
        .set_foreground_remote(Some(sid_r_str.clone()));

    crate::state::remote::route_remote_event(
        &agent,
        &sid_r_str,
        Event::new(
            "r1",
            EventMsg::AgentMessageDelta(zhuye_protocol::event_msg::AgentMessageDelta {
                delta: "remote-1".into(),
            }),
        ),
    );

    crate::services::workspaces::clear_workspace(&agent)
        .await
        .expect("clear_workspace should succeed");
    assert!(!agent.is_foreground_remote());

    crate::state::remote::route_remote_event(
        &agent,
        &sid_r_str,
        Event::new(
            "r1",
            EventMsg::AgentMessageDelta(zhuye_protocol::event_msg::AgentMessageDelta {
                delta: "remote-2".into(),
            }),
        ),
    );

    let first = scoped_rx.try_recv().expect("remote-1");
    let second = scoped_rx.try_recv().expect("remote-2");
    assert_eq!(first.session_id.as_deref(), Some(sid_r_str.as_str()));
    assert_eq!(second.session_id.as_deref(), Some(sid_r_str.as_str()));
}

#[tokio::test]
async fn route_event_tracks_foreground_session_running_after_tool_end_until_turn_complete() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread = agent.sessions().current_thread().unwrap();
    let turn_id = TurnId::new();

    route_event(
        &agent.inner.sessions,
        &thread,
        Some(sid),
        Event::new(
            "t1",
            EventMsg::TurnStarted(zhuye_protocol::event_msg::TurnStartedEvent {
                turn_id,
                user_message_id: None,
            }),
        ),
    );
    assert!(agent.is_session_running(sid));

    route_event(
        &agent.inner.sessions,
        &thread,
        Some(sid),
        Event::new(
            "t1",
            EventMsg::ToolCallEnd(zhuye_protocol::event_msg::ToolCallEndEvent {
                call_id: "c1".into(),
                output: zhuye_protocol::ToolOutput {
                    content: vec![zhuye_protocol::ContentBlock::Text { text: "ok".into() }],
                    is_error: false,
                    metadata: serde_json::Value::Null,
                    elapsed_ms: 1,
                },
                is_error: false,
                elapsed_ms: 1,
                child_id: None,
                args: None,
                tool_name: None,
            }),
        ),
    );
    assert!(
        agent.is_session_running(sid),
        "工具调用完成后、助手最终回复到达前仍须判定为运行中"
    );

    route_event(
        &agent.inner.sessions,
        &thread,
        Some(sid),
        Event::new(
            "t1",
            EventMsg::TurnComplete(zhuye_protocol::event_msg::TurnCompleteEvent {
                turn_id,
                usage: Default::default(),
                status: zhuye_protocol::event_msg::TurnStatus::Success,
                has_pending_continuation: false,
            }),
        ),
    );
    assert!(!agent.is_session_running(sid));
}
