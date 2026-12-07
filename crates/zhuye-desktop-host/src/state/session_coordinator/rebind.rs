//! `rebind_session` —— 将后端 `AgentThread` 换绑到指定会话，协调降级/复用与 Cron 切换。

use std::sync::Arc;

use tracing::{debug, warn};
use zhuye_core::AgentThread;
use zhuye_llm::ChatMessage;
use zhuye_protocol::{PermissionMode, ThreadId, ToolExecutionUncertainEvent};

use super::SessionCoordinator;
use super::background::{clear_background, demote_background, start_forwarder, take_background};
use crate::state::MinimalAgent;
use crate::state::thread_factory::construct_thread;

/// 把 `agent` 的当前线程换绑到指定 `sid`（带历史 preload 与可选权限模式）。
pub(super) fn rebind_session(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
) -> anyhow::Result<()> {
    rebind_session_inner(coord, agent, sid, preload, initial_mode, false)
}

/// 恢复会话时仅为新建线程注入尚未结清的工具执行记录。
pub(super) fn rebind_session_with_recovery(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
    unsettled: Vec<ToolExecutionUncertainEvent>,
) -> anyhow::Result<()> {
    rebind_session_with(
        coord,
        agent,
        sid,
        preload,
        initial_mode,
        false,
        move |agent, sid, preload, mode| {
            let thread = construct_thread(agent, sid, preload, mode)?;
            *thread.config().recovered_tool_executions.lock() = unsettled;
            Ok(thread)
        },
    )
}

/// 强制重绑当前会话（跳过同 id 短路，清理依赖旧配置的后台线程）。
pub(super) fn rebind_session_forced(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
) -> anyhow::Result<()> {
    rebind_session_inner(coord, agent, sid, preload, initial_mode, true)
}

fn rebind_session_inner(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
    force: bool,
) -> anyhow::Result<()> {
    rebind_session_with(
        coord,
        agent,
        sid,
        preload,
        initial_mode,
        force,
        construct_thread,
    )
}

pub(super) fn rebind_session_with(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
    force: bool,
    build: impl FnOnce(
        &MinimalAgent,
        Option<ThreadId>,
        Vec<ChatMessage>,
        Option<PermissionMode>,
    ) -> anyhow::Result<Arc<AgentThread>>,
) -> anyhow::Result<()> {
    let _rebind = coord.rebind_lock.lock();
    if !agent.model_registry_ready() {
        anyhow::bail!("agent 未安装或 registry 未就绪");
    }
    if force && coord.bound_session_id() != Some(sid) {
        debug!("rebind_session: stale forced rebind for {sid}, skipped");
        return Ok(());
    }
    let current_usable = coord.thread.lock().as_ref().is_some_and(|thread| {
        !thread.cancel_token().is_cancelled() && !thread.submission_sender().is_closed()
    });
    if !force
        && coord.bound_session_id() == Some(sid)
        && current_usable
        && agent.inner.pending_rebind_error.lock().is_none()
    {
        debug!("rebind_session: {sid} 已是当前绑定,短路");
        return Ok(());
    }

    let (thread, promoted) = if !force {
        match take_background(coord, sid) {
            Some(warm) => {
                debug!("rebind_session: {sid} promote 后台线程(免重建)");
                (warm, true)
            }
            None => (build(agent, Some(sid), preload, initial_mode)?, false),
        }
    } else {
        (build(agent, Some(sid), preload, initial_mode)?, false)
    };

    let old_thread = coord.current_thread();
    let old_sid = coord.bound_session_id();
    if let Some(old) = old_thread.as_ref() {
        match old_sid {
            Some(osid) if osid != sid && !old.cancel_token().is_cancelled() => {
                demote_background(coord, osid, old.clone());
            }
            _ => {
                if !old.cancel_token().is_cancelled() {
                    old.cancel_token().cancel();
                }
            }
        }
    }
    drop(old_thread);
    if force {
        clear_background(coord);
    }

    if let Some(mut old_driver) = agent.inner.cron_driver.lock().take() {
        old_driver.stop();
    }

    *coord.thread.lock() = Some(thread.clone());
    *agent.inner.task_hook_target.write() = Some(thread.hook_engine());
    *coord.bound_session_id.lock() = Some(sid);
    crate::state::reload::clear_pending_rebind(agent);
    coord
        .rebind_generation
        .send_modify(|generation| *generation += 1);
    agent.activate_plugin_mount(&thread);

    if !promoted {
        start_forwarder(coord, agent, Some(sid));
    }

    let sched_opt = agent.inner.cron_scheduler.read().clone();
    if let Some(mut sched) = sched_opt {
        sched.rebind_sender(Some(thread.submission_sender()));
        *agent.inner.cron_scheduler.write() = Some(sched.clone());
        let new_handle = sched.start(30);
        *agent.inner.cron_driver.lock() = Some(new_handle);
    } else {
        warn!("rebind_session: cron_scheduler 尚未 install,跳过 cron 切向");
    }

    debug!("rebind_session: → {sid} 完成");
    Ok(())
}
