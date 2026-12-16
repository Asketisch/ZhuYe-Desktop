//! 热重载、会话切绑与回合生命周期中的 `goal-mode` 状态追踪、持久化与恢复辅助。

use chrono::Utc;
use zhuye_protocol::{AbortReason, Event, EventMsg, GoalState, GoalStatus, ThreadId};

use crate::services::sessions::goal_sidecar::{
    PersistedGoalRecord, is_transient_interruption_code, paused_record, read_goal_sidecar,
    write_goal_sidecar,
};
use crate::session_replay::sessions_base;
use crate::state::MinimalAgent;
use crate::state::agent::MinimalAgentInner;

/// 从已挂载线程读取当前活跃的 Goal 状态快照（未启用或已清空时返回 `None`）。
pub(crate) fn read_goal_snapshot(thread: &zhuye_core::AgentThread) -> Option<GoalState> {
    thread.goal_snapshot()
}

/// 在 `start_forwarder` 消费每条会话事件时追踪 Goal 生命周期，并持久化 `_goals/<id>.goal` 侧车。
pub(crate) fn track_goal_event(
    inner: &MinimalAgentInner,
    thread: &std::sync::Arc<zhuye_core::AgentThread>,
    sid: Option<ThreadId>,
    event: &Event,
) {
    let Some(sid) = sid else {
        return;
    };
    let interested = matches!(
        event.msg,
        EventMsg::TurnStarted(_) | EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_)
    ) || matches!(&event.msg, EventMsg::Error(err) if err.code.starts_with("GOAL_"));
    if !interested {
        return;
    }
    // 忽略已被新线程替换的垂死旧 forwarder，防止并发中止事件覆写新线程的恢复态。
    if !inner.sessions.owns_thread_for_session(sid, thread) {
        return;
    }
    let Some(base) = sessions_base() else {
        return;
    };

    match &event.msg {
        EventMsg::TurnStarted(_) => {
            if let Some(snap) = thread.goal_snapshot()
                && snap.status == GoalStatus::Active
            {
                inner.active_goal_cache.lock().insert(sid, snap.clone());
                let rec = active_record(snap);
                let _ = write_goal_sidecar(&base, sid, &rec);
            }
        }
        EventMsg::Error(err) if err.code.starts_with("GOAL_") => {
            let cached = inner
                .active_goal_cache
                .lock()
                .get(&sid)
                .cloned()
                .or_else(|| thread.goal_snapshot());
            let Some(mut snap) = cached else {
                return;
            };
            if let Some(details) = err.details.as_ref() {
                if let Some(tc) = details
                    .get("turn_count")
                    .or_else(|| details.get("turns_done"))
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                {
                    snap.turn_count = snap.turn_count.max(tc);
                }
                if let Some(toks) = details.get("tokens_used").and_then(|v| v.as_u64()) {
                    snap.tokens_used = snap.tokens_used.max(toks);
                }
            }
            inner
                .recent_goal_stop_error
                .lock()
                .insert(sid, (err.code.clone(), err.message.clone()));
            let rec = paused_record(snap, &err.code, Some(err.message.clone()), true);
            let _ = write_goal_sidecar(&base, sid, &rec);
        }
        EventMsg::TurnAborted(ev) => {
            let snap = thread
                .goal_snapshot()
                .or_else(|| inner.active_goal_cache.lock().get(&sid).cloned());
            let Some(snap) = snap else {
                return;
            };
            match &ev.reason {
                AbortReason::UserInterrupt => {
                    inner.active_goal_cache.lock().remove(&sid);
                    let rec = paused_record(snap, "UserInterrupt", None, true);
                    let _ = write_goal_sidecar(&base, sid, &rec);
                }
                AbortReason::Error { code, message } => {
                    inner.active_goal_cache.lock().insert(sid, snap.clone());
                    let rec = paused_record(snap, code, Some(message.clone()), true);
                    let _ = write_goal_sidecar(&base, sid, &rec);
                }
                AbortReason::Shutdown => {
                    let rec = paused_record(snap, "Shutdown", None, true);
                    let _ = write_goal_sidecar(&base, sid, &rec);
                }
            }
        }
        EventMsg::TurnComplete(_) => {
            let stop_err = inner.recent_goal_stop_error.lock().remove(&sid);
            if stop_err.is_some() {
                inner.active_goal_cache.lock().remove(&sid);
                return;
            }
            if let Some(snap) = thread.goal_snapshot() {
                inner.active_goal_cache.lock().insert(sid, snap.clone());
                let rec = active_record(snap);
                let _ = write_goal_sidecar(&base, sid, &rec);
            } else if let Some(prev) = inner.active_goal_cache.lock().remove(&sid) {
                let rec = paused_record(prev, "Complete", None, false);
                let _ = write_goal_sidecar(&base, sid, &rec);
            }
        }
        _ => {}
    }
}

/// 显式提交 `Op::EnterGoalMode` 后立刻落盘并缓存活跃目标快照。
pub(crate) fn record_entered_goal(agent: &MinimalAgent, sid: ThreadId) {
    let Some(snap) = agent.goal_snapshot() else {
        return;
    };
    agent.inner.recent_goal_stop_error.lock().remove(&sid);
    agent
        .inner
        .active_goal_cache
        .lock()
        .insert(sid, snap.clone());
    if let Some(base) = sessions_base() {
        let rec = active_record(snap);
        let _ = write_goal_sidecar(&base, sid, &rec);
    }
}

/// 显式退出或放弃 Goal 后清理缓存并更新侧车 `resumable = false`。
pub(crate) fn record_exited_goal(
    agent: &MinimalAgent,
    sid: ThreadId,
    code: &str,
    fallback_state: Option<GoalState>,
) {
    agent.inner.recent_goal_stop_error.lock().remove(&sid);
    let prev = agent
        .inner
        .active_goal_cache
        .lock()
        .remove(&sid)
        .or_else(|| agent.goal_snapshot());
    let Some(base) = sessions_base() else {
        return;
    };
    let existing = read_goal_sidecar(&base, sid).map(|r| r.state);
    if let Some(state) = prev.or(existing).or(fallback_state) {
        let rec = paused_record(state, code, None, false);
        let _ = write_goal_sidecar(&base, sid, &rec);
    }
}

/// 热重载/切模型重绑前捕获当前会话仍应无感保活的 Goal 状态。
///
/// 返回 `Some((state, false))`（`reset_stop_counters = false` 保留原阻塞/无进展计数），
/// 覆盖：1) 线程内仍活跃的 `GoalController`；2) 刚因供应商/网络报错 `TurnAborted` 停下的目标。
pub(crate) fn capture_goal_reload_snapshot(agent: &MinimalAgent) -> Option<(GoalState, bool)> {
    let sid = agent.bound_session_id()?;
    if let Some(snap) = agent.current_thread().and_then(|t| read_goal_snapshot(&t))
        && snap.status == GoalStatus::Active
    {
        return Some((snap, false));
    }
    let sidecar = sessions_base().and_then(|base| read_goal_sidecar(&base, sid))?;
    if sidecar.resumable && is_transient_interruption_code(sidecar.stop_code.as_deref()) {
        return Some((sidecar.state, false));
    }
    None
}

/// 热重绑或插件重载完成后，把已恢复活跃的 Goal 重新同步回缓存与侧车。
pub(crate) fn sync_restored_goal_after_reload(agent: &MinimalAgent, sid: ThreadId) {
    if let Some(snap) = agent.goal_snapshot()
        && snap.status == GoalStatus::Active
    {
        record_entered_goal(agent, sid);
    }
}

fn active_record(mut state: GoalState) -> PersistedGoalRecord {
    state.status = GoalStatus::Active;
    PersistedGoalRecord {
        state,
        stop_code: None,
        stop_reason: None,
        resumable: true,
        updated_at: Utc::now(),
    }
}
