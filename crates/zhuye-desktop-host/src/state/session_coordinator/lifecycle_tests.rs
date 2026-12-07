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
    assert!(coord.background_running.lock().contains(&sid));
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
    assert!(!coord.background_running.lock().contains(&sid));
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
    agent.sessions().active_turn_sessions.lock().insert(sid_a);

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
    assert!(
        !agent
            .sessions()
            .background
            .lock()
            .iter()
            .any(|(s, _)| *s == sid_a),
        "停用后台会话必须从后台表摘除"
    );
    assert!(!agent.sessions().background_running.lock().contains(&sid_a));
    assert!(
        !agent
            .sessions()
            .active_turn_sessions
            .lock()
            .contains(&sid_a)
    );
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
