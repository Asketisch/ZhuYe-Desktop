//! 后台会话保活表、事件前/后台分流与 forwarder 生命周期管理。

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use zhuye_core::AgentThread;
use zhuye_protocol::{Event, EventMsg, ThreadId};

use super::{MAX_BACKGROUND_THREADS, SessionCoordinator};
use crate::state::MinimalAgent;

/// 事件路由：当前前台线程进 `session_tx`，其余有归属会话线程带 `sid` 进 `background_tx`。
pub(super) fn route_event(
    coord: &SessionCoordinator,
    thread: &Arc<AgentThread>,
    sid: Option<ThreadId>,
    event: Event,
) {
    let current = coord.thread.lock();
    if current
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, thread))
    {
        coord.emit_session_event(event);
    } else if let Some(sid) = sid {
        coord.emit_background_event(sid, event);
    }
}

/// 跟踪每个会话的 Turn 运行状态（服务后台表驱逐优先级与 re-demote 恢复）。
pub(super) fn track_running(coord: &SessionCoordinator, sid: Option<ThreadId>, event: &Event) {
    let Some(sid) = sid else { return };
    let mut running = coord.background_running.lock();
    let mut active = coord.active_turn_sessions.lock();
    match &event.msg {
        EventMsg::TurnStarted(_) => {
            running.insert(sid);
            active.insert(sid);
        }
        EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_) | EventMsg::ShutdownComplete => {
            running.remove(&sid);
            active.remove(&sid);
        }
        _ => {}
    }
}

/// 启动 session 事件转发任务：从 `AgentThread::subscribe_session()` 接收并分流。
pub(super) fn start_forwarder(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: Option<ThreadId>,
) {
    let Some(thread) = coord.current_thread() else {
        tracing::error!("[zhuye-gui] start called before install_agent_thread");
        return;
    };

    let mut session_rx = thread.subscribe_session();
    coord.forwarder_count.fetch_add(1, Ordering::Relaxed);
    let inner = agent.inner.clone();
    agent.spawn_task(async move {
        tracing::info!("[zhuye-gui] session forward task started");
        while let Some(event) = session_rx.recv().await {
            track_running(&inner.sessions, sid, &event);
            // 对带 submission id 的同步应答（SideChannel / PluginState / Error /
            // PromptList / PromptSwitched），`state::submit` 已从 per-turn 通道转发；
            // 与上游 `exec/src/serve.rs` 同口径跳过广播副本，避免前端/测试收到双份事件。
            if event.id != zhuye_protocol::EVENT_ID_NONE
                && matches!(
                    event.msg,
                    EventMsg::SideChannelStarted(_)
                        | EventMsg::SideChannelFinished(_)
                        | EventMsg::SideChannelStatus(_)
                        | EventMsg::PluginState(_)
                        | EventMsg::Error(_)
                        | EventMsg::PromptList(_)
                        | EventMsg::PromptSwitched(_)
                )
            {
                continue;
            }
            route_event(&inner.sessions, &thread, sid, event);
        }
        tracing::warn!("[zhuye-gui] session forward task exited (AgentThread closed)");
    });
}

/// 从后台表取出并恢复目标会话线程（若已死则返回 `None` 走重建）。
pub(super) fn take_background(
    coord: &SessionCoordinator,
    sid: ThreadId,
) -> Option<Arc<AgentThread>> {
    let mut bg = coord.background.lock();
    let at = bg.iter().position(|(s, _)| *s == sid)?;
    let (_, thread) = bg.remove(at);
    drop(bg);
    coord.background_running.lock().remove(&sid);
    if thread.cancel_token().is_cancelled() || thread.submission_sender().is_closed() {
        coord.active_turn_sessions.lock().remove(&sid);
        tracing::debug!("rebind_session: {sid} 后台线程已不可用,走重建");
        return None;
    }
    Some(thread)
}

/// 将切走的会话线程降级至后台保活表，超限按「空闲优先、最旧兜底」驱逐。
pub(super) fn demote_background(
    coord: &SessionCoordinator,
    sid: ThreadId,
    thread: Arc<AgentThread>,
) {
    if coord.active_turn_sessions.lock().contains(&sid) {
        coord.background_running.lock().insert(sid);
    }
    let mut evicted: Vec<(ThreadId, Arc<AgentThread>)> = Vec::new();
    {
        let mut bg = coord.background.lock();
        bg.retain(|(s, _)| *s != sid);
        bg.push((sid, thread));
        while bg.len() > MAX_BACKGROUND_THREADS {
            let running = coord.background_running.lock();
            let idx = bg
                .iter()
                .position(|(s, t)| !running.contains(s) && !has_live_background_tasks(t))
                .unwrap_or(0);
            drop(running);
            evicted.push(bg.remove(idx));
        }
    }
    for (evicted_sid, evicted_thread) in evicted {
        tracing::info!("rebind_session: 后台表超限,驱逐会话 {evicted_sid}");
        cancel_and_notify_background_exit(coord, evicted_sid, &evicted_thread);
    }
}

/// 热重载强制清场：取消并清空全部后台线程。
pub(super) fn clear_background(coord: &SessionCoordinator) {
    let drained: Vec<(ThreadId, Arc<AgentThread>)> = std::mem::take(&mut *coord.background.lock());
    coord.background_running.lock().clear();
    {
        let mut active = coord.active_turn_sessions.lock();
        for (sid, _) in &drained {
            active.remove(sid);
        }
    }
    for (sid, thread) in drained {
        tracing::info!("rebind_session: 热重载清场,取消后台会话 {sid}");
        if !thread.cancel_token().is_cancelled() {
            thread.cancel_token().cancel();
        }
        coord.emit_background_event(sid, Event::new("", EventMsg::ShutdownComplete));
    }
}

/// 删除或归档会话时清理仍在后台运行的同会话线程，杜绝僵尸运行或 promote 复活。
pub(super) fn remove_background_for_deactivate(coord: &SessionCoordinator, sid: ThreadId) {
    let removed = {
        let mut bg = coord.background.lock();
        bg.iter()
            .position(|(s, _)| *s == sid)
            .map(|pos| bg.remove(pos))
    };
    coord.background_running.lock().remove(&sid);
    coord.active_turn_sessions.lock().remove(&sid);
    if let Some((removed_sid, thread)) = removed {
        tracing::info!("deactivate_session: 取消并清理后台会话 {removed_sid}");
        if !thread.cancel_token().is_cancelled() {
            thread.cancel_token().cancel();
        }
        coord.emit_background_event(removed_sid, Event::new("", EventMsg::ShutdownComplete));
    }
}

/// 返回后台表中当前仍在运行（活跃 Turn 或活跃后台进程）的会话 ID 集合。
pub(super) fn live_background_session_ids(coord: &SessionCoordinator) -> HashSet<ThreadId> {
    let bg = coord.background.lock();
    let active = coord.active_turn_sessions.lock();
    let running = coord.background_running.lock();
    bg.iter()
        .filter(|(sid, thread)| {
            !thread.cancel_token().is_cancelled()
                && (running.contains(sid)
                    || active.contains(sid)
                    || has_live_background_tasks(thread))
        })
        .map(|(sid, _)| *sid)
        .collect()
}

fn has_live_background_tasks(thread: &AgentThread) -> bool {
    thread.background_tasks().snapshot().iter().any(|task| {
        matches!(
            task.status,
            zhuye_core::BackgroundTaskStatus::Pending | zhuye_core::BackgroundTaskStatus::Running
        )
    })
}

fn cancel_and_notify_background_exit(
    coord: &SessionCoordinator,
    sid: ThreadId,
    thread: &Arc<AgentThread>,
) {
    coord.background_running.lock().remove(&sid);
    coord.active_turn_sessions.lock().remove(&sid);
    if !thread.cancel_token().is_cancelled() {
        thread.cancel_token().cancel();
    }
    coord.emit_background_event(sid, Event::new("", EventMsg::ShutdownComplete));
}
