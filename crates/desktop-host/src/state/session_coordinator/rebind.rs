//! `rebind_session` —— 将后端 `AgentThread` 换绑到指定会话，协调降级/复用与 Cron 切换。

use std::sync::Arc;

use tracing::{debug, warn};
use zhuye_core::AgentThread;
use zhuye_llm::ChatMessage;
use zhuye_protocol::{PermissionMode, ThreadId};

use super::SessionCoordinator;
use super::background::{clear_background, demote_background, start_forwarder, take_background};
use crate::state::MinimalAgent;
use crate::state::thread_factory::construct_thread_with_restore;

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

/// 恢复历史会话:把 `SessionLedger` 水合投影接入换绑后的线程(exec
/// `bootstrap_resumed` 同款单源)。水合在 `rebind_session_with` 内部、
/// 线程实际就位(新建或后台暖线程提升)之后统一生效;同会话短路时不注入。
pub(super) fn rebind_session_with_recovery(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    hydrated: zhuye_core::HydratedSession,
    initial_mode: Option<PermissionMode>,
) -> anyhow::Result<()> {
    let initial_prompt = hydrated.prompt_selection.clone().flatten();
    rebind_session_with(
        coord,
        agent,
        sid,
        hydrated.initial_messages.clone(),
        initial_mode,
        false,
        |a, s, p, m| construct_thread_with_restore(a, s, p, m, initial_prompt.clone(), None),
        Some(hydrated),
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

/// 强制重绑当前会话并沿用旧线程上的提示词选择与需保活的 Goal 状态。
pub(super) fn rebind_session_forced_with_restore(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
    initial_prompt: Option<zhuye_protocol::PromptSelection>,
    initial_goal: Option<(zhuye_protocol::GoalState, bool)>,
) -> anyhow::Result<()> {
    rebind_session_with(
        coord,
        agent,
        sid,
        preload,
        initial_mode,
        true,
        |a, s, p, m| {
            construct_thread_with_restore(
                a,
                s,
                p,
                m,
                initial_prompt.clone(),
                initial_goal.clone(),
            )
        },
        None,
    )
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
        |a, s, p, m| {
            let initial_prompt = if !force && coord.bound_session_id().is_none() {
                a.inner.pending_unbound_prompt_selection.lock().clone()
            } else {
                None
            };
            construct_thread_with_restore(a, s, p, m, initial_prompt, None)
        },
        None,
    )
}

#[allow(clippy::too_many_arguments)]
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
    // 会话启动水合投影(`Some` 仅恢复路径携带):prompt 快照 / 污点源 /
    // 动态清单 / 提示词选择 / 未决工具执行写入线程 config;`pre_hydrated`
    // 槽让引擎首轮 `SessionLedger::open` 直接复用本投影,不再重放 JSONL。
    hydrate: Option<zhuye_core::HydratedSession>,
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
    // 会话启动水合(exec `bootstrap_resumed` 同款):无论新建还是 promote,
    // 只要是本次换绑真正就位的线程就注入恢复投影;短路路径不会走到这里。
    if let Some(hydrated) = hydrate {
        zhuye_core::SessionLedger::apply_hydrated_to_config(&hydrated, thread.config(), false);
        *thread.config().pre_hydrated.lock() = Some(hydrated);
    }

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
    if !force {
        *agent.inner.pending_unbound_prompt_selection.lock() = None;
    }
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
