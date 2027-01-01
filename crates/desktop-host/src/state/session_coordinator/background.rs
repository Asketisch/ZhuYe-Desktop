//! 后台会话保活表、事件前/后台分流与 forwarder 生命周期管理。

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use zhuye_core::AgentThread;
use zhuye_protocol::{Event, EventMsg, ThreadId};

use super::{BackgroundHotSwitchParams, MAX_BACKGROUND_THREADS, SessionCoordinator};
use crate::state::MinimalAgent;

/// 事件路由：在统一作用域通道保留归属 `sid` 投递；过期的无归属占位线程事件直接丢弃。
pub(super) fn route_event(
    coord: &SessionCoordinator,
    thread: &Arc<AgentThread>,
    sid: Option<ThreadId>,
    event: Event,
) {
    // 判定完立即释放 `thread` 锁，避免持锁执行广播投递。
    let is_foreground = coord
        .thread
        .lock()
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, thread));
    if !is_foreground && sid.is_none() {
        return;
    }
    if is_foreground || sid.is_some_and(|s| contains_thread_for_session(coord, s, thread)) {
        track_running(coord, sid, &event);
    }
    coord.emit_scoped_thread_event(sid, is_foreground, event);
}

/// 跟踪每个会话的 Turn 运行状态（服务后台表驱逐优先级与 re-demote 恢复）。
pub(super) fn track_running(coord: &SessionCoordinator, sid: Option<ThreadId>, event: &Event) {
    let Some(sid) = sid else { return };
    // 非生命周期事件直接短路，流式增量零锁争用。
    let is_start = matches!(event.msg, EventMsg::TurnStarted(_));
    let is_stop = matches!(
        event.msg,
        EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_) | EventMsg::ShutdownComplete
    );
    if !is_start && !is_stop {
        return;
    }
    let mut state = coord.bg_state.lock();
    if is_start {
        state.running.insert(sid);
        state.active_turns.insert(sid);
    } else {
        state.running.remove(&sid);
        state.active_turns.remove(&sid);
    }
}

/// 启动 session 事件转发任务：从 `AgentThread::subscribe_session_managed()` 接收并分流。
pub(super) fn start_forwarder(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: Option<ThreadId>,
) {
    let Some(thread) = coord.current_thread() else {
        tracing::error!("[zhuye-gui] start called before install_agent_thread");
        return;
    };

    const SESSION_FORWARDER_CAP: usize = 2048;
    let mut session_rx = thread.subscribe_session_managed(SESSION_FORWARDER_CAP);
    coord.forwarder_count.fetch_add(1, Ordering::Relaxed);
    let inner = agent.inner.clone();
    agent.spawn_task(async move {
        tracing::info!("[zhuye-gui] session forward task started");
        while let Some(item) = session_rx.recv().await {
            let event = match item {
                zhuye_core::SessionSubscriptionEvent::Event(ev) => *ev,
                zhuye_core::SessionSubscriptionEvent::Lagged(dropped) => {
                    tracing::warn!(
                        session_id = ?sid,
                        dropped,
                        "[zhuye-gui] session subscription lagged; re-syncing pending interactions"
                    );
                    if let Some(target_sid) = sid {
                        let sync_ev = Event::new(
                            zhuye_protocol::EVENT_ID_NONE,
                            EventMsg::PendingInteractions(
                                zhuye_protocol::PendingInteractionsEvent {
                                    session_id: target_sid,
                                    interactions: thread.pending_interactions(),
                                },
                            ),
                        );
                        route_event(&inner.sessions, &thread, sid, sync_ev);
                        let mode = thread.config().permission_mode();
                        let mode_ev = Event::new(
                            zhuye_protocol::EVENT_ID_NONE,
                            EventMsg::PermissionModeChanged(
                                zhuye_protocol::PermissionModeChangedEvent {
                                    from: mode,
                                    to: mode,
                                },
                            ),
                        );
                        route_event(&inner.sessions, &thread, sid, mode_ev);
                        // 修复原因/依据：Lagged 若丢弃 TurnComplete/TurnAborted，会导致 running/active_turns 永久卡死。
                        if !thread.has_active_turns() {
                            let mut state = inner.sessions.bg_state.lock();
                            state.running.remove(&target_sid);
                            state.active_turns.remove(&target_sid);
                        }
                    }
                    continue;
                }
            };
            track_running(&inner.sessions, sid, &event);
            if let Some(target_sid) = sid {
                inner.sessions.observe_live_preview(target_sid, &event);
            }
            crate::state::reload::goal::track_goal_event(&inner, &thread, sid, &event);
            // 对带 submission id 的同步应答（SideChannel / PluginState / Error /
            // PromptList / PromptSwitched），`state::submit` 已从 per-turn 通道转发；
            // 与上游 `exec/src/serve.rs` 同口径跳过广播副本，避免前端/测试收到双份事件。
            // Goal 续跑回合不经宿主 submit，其 Error（如 GOAL_NO_PROGRESS）必须从会话广播放行。
            if event.id != zhuye_protocol::EVENT_ID_NONE
                && matches!(
                    event.msg,
                    EventMsg::SideChannelStarted(_)
                        | EventMsg::SideChannelFinished(_)
                        | EventMsg::SideChannelStatus(_)
                        | EventMsg::PluginState(_)
                        | EventMsg::PromptList(_)
                        | EventMsg::PromptSwitched(_)
                )
            {
                continue;
            }
            if event.id != zhuye_protocol::EVENT_ID_NONE
                && matches!(event.msg, EventMsg::Error(_))
                && inner.sessions.is_host_submission(&event.id)
            {
                continue;
            }
            route_event(&inner.sessions, &thread, sid, event);
        }
        inner
            .sessions
            .forwarder_count
            .fetch_sub(1, Ordering::Relaxed);
        tracing::warn!("[zhuye-gui] session forward task exited (AgentThread closed)");
    });
}

/// 从后台表取出并恢复目标会话线程（若已死则返回 `None` 走重建）。
pub(super) fn take_background(
    coord: &SessionCoordinator,
    sid: ThreadId,
) -> Option<Arc<AgentThread>> {
    let thread = {
        let mut state = coord.bg_state.lock();
        let at = state.threads.iter().position(|(s, _)| *s == sid)?;
        let (_, thread) = state.threads.remove(at);
        state.running.remove(&sid);
        if thread.cancel_token().is_cancelled() || thread.submission_sender().is_closed() {
            state.active_turns.remove(&sid);
            None
        } else {
            Some(thread)
        }
    };
    if thread.is_none() {
        tracing::debug!("rebind_session: {sid} 后台线程已不可用,走重建");
    }
    thread
}

/// 将切走的会话线程降级至后台保活表，超限按「空闲优先、最旧兜底」驱逐。
pub(super) fn demote_background(
    coord: &SessionCoordinator,
    sid: ThreadId,
    thread: Arc<AgentThread>,
) {
    let mut evicted: Vec<(ThreadId, Arc<AgentThread>)> = Vec::new();
    {
        let mut state = coord.bg_state.lock();
        if state.active_turns.contains(&sid) {
            state.running.insert(sid);
        }
        state.threads.retain(|(s, _)| *s != sid);
        state.threads.push((sid, thread));
        while state.threads.len() > MAX_BACKGROUND_THREADS {
            let idx = state
                .threads
                .iter()
                .position(|(s, t)| !state.running.contains(s) && !has_live_background_tasks(t))
                .unwrap_or(0);
            let (ev_sid, ev_thread) = state.threads.remove(idx);
            state.running.remove(&ev_sid);
            state.active_turns.remove(&ev_sid);
            evicted.push((ev_sid, ev_thread));
        }
    }
    for (evicted_sid, evicted_thread) in evicted {
        tracing::info!("rebind_session: 后台表超限,驱逐会话 {evicted_sid}");
        if !evicted_thread.cancel_token().is_cancelled() {
            evicted_thread.cancel_token().cancel();
        }
        coord.emit_background_event(evicted_sid, Event::new("", EventMsg::ShutdownComplete));
    }
}

/// 热重载未绑定会话时清理空闲后台暖线程，防止陈旧配置快照随切回复活；仍在运行的后台会话保留。
pub(super) fn prune_idle_background(coord: &SessionCoordinator) {
    let pruned: Vec<(ThreadId, Arc<AgentThread>)> = {
        let mut state = coord.bg_state.lock();
        let mut keep = Vec::with_capacity(state.threads.len());
        let mut drop_list = Vec::new();
        for (sid, thread) in std::mem::take(&mut state.threads) {
            let active = !thread.cancel_token().is_cancelled()
                && (state.running.contains(&sid)
                    || state.active_turns.contains(&sid)
                    || has_live_background_tasks(&thread));
            if active {
                keep.push((sid, thread));
            } else {
                state.running.remove(&sid);
                state.active_turns.remove(&sid);
                drop_list.push((sid, thread));
            }
        }
        state.threads = keep;
        drop_list
    };
    for (sid, thread) in pruned {
        tracing::info!("hot_reload: 清理持有旧配置快照的空闲后台会话 {sid}");
        if !thread.cancel_token().is_cancelled() {
            thread.cancel_token().cancel();
        }
        coord.emit_background_event(sid, Event::new("", EventMsg::ShutdownComplete));
    }
}

/// 将热更新的 token_budget / cache_warming / max_iterations 运行期参数同步到保留在后台的线程。
pub(super) fn sync_background_runtime_tuning(
    coord: &SessionCoordinator,
    token_budget: Option<Option<u64>>,
    cache_warming: Option<zhuye_llm::CacheWarmingSettings>,
    max_iterations: Option<u32>,
) {
    let threads: Vec<Arc<AgentThread>> = {
        let state = coord.bg_state.lock();
        state
            .threads
            .iter()
            .map(|(_, thread)| Arc::clone(thread))
            .collect()
    };
    for thread in threads {
        if let Some(budget) = token_budget {
            thread.config().set_token_budget(budget);
        }
        if let Some(settings) = cache_warming.clone() {
            thread.config().enable_cache_warming(settings);
        }
        if let Some(limit) = max_iterations {
            thread.config().set_max_iterations(limit);
        }
    }
}

/// 将热切换的模型、上下文窗口覆盖、压缩阈值与路由策略原地同步到所有保留在后台的线程（不中断在途回合）。
///
/// 修复依据：原签名平铺 8 个参数触发 clippy::too_many_arguments（8/7 被清单级
/// `clippy::all = "deny"` 拒绝），参数收敛进 `BackgroundHotSwitchParams`。
pub(super) fn sync_background_model_hot_switch(
    coord: &SessionCoordinator,
    params: &BackgroundHotSwitchParams<'_>,
) {
    let trigger_policy = zhuye_core::config::compact_trigger_policy(
        params.compact_trigger_tokens,
        params.compact_trigger_ratio,
    );
    let threads: Vec<Arc<AgentThread>> = {
        let state = coord.bg_state.lock();
        state
            .threads
            .iter()
            .map(|(_, thread)| Arc::clone(thread))
            .collect()
    };
    for thread in threads {
        let cfg = thread.config();
        cfg.set_model(params.model_spec.to_string());
        cfg.set_context_window_overrides(params.context_window_overrides.clone());
        if params.sync_routing {
            cfg.set_policy(Arc::clone(params.policy));
            cfg.set_effort_model_routes(params.effort_model_routes.clone());
        }
        if let Some(m4) = cfg.m4.as_ref() {
            // TriggerPolicy 为 Copy 类型，克隆无意义（clippy::clone_on_copy 拒绝）。
            m4.compactor.set_trigger_policy(trigger_policy);
        }
        cfg.bump_cache_generation();
    }
}

/// 删除或归档会话时清理仍在后台运行的同会话线程，杜绝僵尸运行或 promote 复活。
pub(super) fn remove_background_for_deactivate(coord: &SessionCoordinator, sid: ThreadId) {
    let removed = {
        let mut state = coord.bg_state.lock();
        state.running.remove(&sid);
        state.active_turns.remove(&sid);
        state
            .threads
            .iter()
            .position(|(s, _)| *s == sid)
            .map(|pos| state.threads.remove(pos))
    };
    if let Some((removed_sid, thread)) = removed {
        tracing::info!("deactivate_session: 取消并清理后台会话 {removed_sid}");
        if !thread.cancel_token().is_cancelled() {
            thread.cancel_token().cancel();
        }
        coord.emit_background_event(removed_sid, Event::new("", EventMsg::ShutdownComplete));
    }
}

/// 判断指定会话在宿主机前台或后台线程中是否仍处于运行中（含活跃回合或活跃后台命令）。
pub(super) fn is_session_running(coord: &SessionCoordinator, sid: ThreadId) -> bool {
    let fg_matches = *coord.bound_session_id.lock() == Some(sid);
    let fg_thread = if fg_matches {
        coord.thread.lock().clone()
    } else {
        None
    };
    let (active_flag, bg_thread) = {
        let state = coord.bg_state.lock();
        let active_flag = state.running.contains(&sid) || state.active_turns.contains(&sid);
        let bg_thread = state
            .threads
            .iter()
            .find(|(s, _)| *s == sid)
            .map(|(_, t)| Arc::clone(t));
        (active_flag, bg_thread)
    };
    if let Some(thread) = fg_thread.or(bg_thread) {
        return !thread.cancel_token().is_cancelled()
            && (active_flag || thread.has_active_turns() || has_live_background_tasks(&thread));
    }
    false
}

/// 返回后台表中当前仍在运行（活跃 Turn 或活跃后台进程）的会话 ID 集合。
pub(super) fn live_background_session_ids(coord: &SessionCoordinator) -> HashSet<ThreadId> {
    let snapshot: Vec<(ThreadId, Arc<AgentThread>, bool)> = {
        let state = coord.bg_state.lock();
        state
            .threads
            .iter()
            .map(|(sid, thread)| {
                let active_flag = state.running.contains(sid) || state.active_turns.contains(sid);
                (*sid, Arc::clone(thread), active_flag)
            })
            .collect()
    };
    snapshot
        .into_iter()
        .filter(|(_, thread, active_flag)| {
            !thread.cancel_token().is_cancelled()
                && (*active_flag || thread.has_active_turns() || has_live_background_tasks(thread))
        })
        .map(|(sid, _, _)| sid)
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

/// 判断给定 `thread` 是否仍登记在 `sid` 的后台保活列表中。
pub(super) fn contains_thread_for_session(
    coord: &SessionCoordinator,
    sid: ThreadId,
    thread: &Arc<AgentThread>,
) -> bool {
    coord
        .bg_state
        .lock()
        .threads
        .iter()
        .any(|(s, t)| *s == sid && Arc::ptr_eq(t, thread))
}

/// 查找后台保活表中指定的会话线程句柄（供移动端 Web 实时挂载，不摘除后台表）。
pub(super) fn find_background_thread(
    coord: &SessionCoordinator,
    sid: ThreadId,
) -> Option<Arc<AgentThread>> {
    coord
        .bg_state
        .lock()
        .threads
        .iter()
        .find(|(s, _)| *s == sid)
        .map(|(_, t)| Arc::clone(t))
}

/// 列出后台保活表中全部 `(ThreadId, Arc<AgentThread>)` 快照。
pub(super) fn list_background_threads(
    coord: &SessionCoordinator,
) -> Vec<(ThreadId, Arc<AgentThread>)> {
    coord
        .bg_state
        .lock()
        .threads
        .iter()
        .map(|(s, t)| (*s, Arc::clone(t)))
        .collect()
}
