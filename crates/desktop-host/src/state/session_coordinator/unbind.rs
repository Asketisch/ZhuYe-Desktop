//! `unbind_foreground` —— 切回首页、打开新目录或停用前台会话时无损解绑当前会话。
//!
//! 关键不变量：
//! - 若当前存在已绑定真实会话 (`Some(old_sid)`)，将其无损降级至后台保活表，**绝不取消运行中任务**；
//! - 立即清空 `bound_session_id`、远程前台插槽、旧 `cron_driver`、`goal_queue` 与未绑定提示词暂存；
//! - 若宿主模型注册表已就绪且需要重置工作区或原槽曾绑定真实会话，则基于最新 `agent.workspace()`
//!   构建新的占位 `AgentThread`（保持 `current_thread().is_some()` 不变量）并启动唯一占位转发器。

use tracing::warn;
use zhuye_protocol::PermissionMode;

use super::SessionCoordinator;
use super::background::{demote_background, start_forwarder};
use crate::state::MinimalAgent;
use crate::state::exec_tools::unwire_goal_queue;
use crate::state::thread_factory::construct_thread_with_restore;

/// 将当前前台会话退居后台并恢复到基于最新工作区的未绑定占位态。
///
/// 调用方必须已持有 `transition_lock`。当 `force_rebuild_placeholder` 为真
/// （例如切换了主工作区目录或当前线程已取消）或原前台绑定了真实会话时，重新构建占位线程。
pub(super) fn unbind_foreground(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    force_rebuild_placeholder: bool,
) -> anyhow::Result<()> {
    let _rebind = coord.rebind_lock.lock();
    coord.detach_foreground_remote_session();
    *agent.inner.pending_unbound_prompt_selection.lock() = None;

    let old_sid = coord.bound_session_id.lock().take();
    let current_cancelled = coord
        .thread
        .lock()
        .as_ref()
        .is_some_and(|t| t.cancel_token().is_cancelled() || t.submission_sender().is_closed());
    let need_rebuild = old_sid.is_some()
        || force_rebuild_placeholder
        || current_cancelled
        || coord.thread.lock().is_none();

    if !need_rebuild {
        return Ok(());
    }

    // 停用旧前台独占的 goal-queue 工具与队列驱动，避免首页/新目录视图误触发原会话目标流。
    unwire_goal_queue(agent);

    if let Some(mut old_driver) = agent.inner.cron_driver.lock().take() {
        old_driver.stop();
    }

    // 若尚未完成 `install_agent_thread`（常见于轻量单元测试），只清理绑定与驱动即可。
    if !agent.model_registry_ready() {
        let old_thread = coord.thread.lock().take();
        if let (Some(osid), Some(old)) = (old_sid, old_thread)
            && !old.cancel_token().is_cancelled()
        {
            demote_background(coord, osid, old);
        }
        if let Some(scheduler) = agent.inner.cron_scheduler.write().as_mut() {
            scheduler.rebind_sender(None);
        }
        return Ok(());
    }

    let placeholder = construct_thread_with_restore(
        agent,
        None,
        Vec::new(),
        None::<PermissionMode>,
        None,
        None,
    )?;

    let old_thread = {
        let mut slot = coord.thread.lock();
        let prev = slot.take();
        *slot = Some(placeholder.clone());
        prev
    };
    if let Some(old) = old_thread {
        if let Some(osid) = old_sid
            && !old.cancel_token().is_cancelled()
        {
            demote_background(coord, osid, old);
        } else if !old.cancel_token().is_cancelled() {
            // 原为无归属占位线程：静默取消旧占位，只保留最新工作区的占位线程。
            old.cancel_token().cancel();
        }
    }

    *agent.inner.task_hook_target.write() = Some(placeholder.hook_engine());
    crate::state::reload::clear_pending_rebind(agent);
    coord
        .rebind_generation
        .send_modify(|generation| *generation += 1);

    // 单个线程严格对应唯一转发器（此处为新建的占位线程启动，sid = None）。
    start_forwarder(coord, agent, None);

    let sched_opt = agent.inner.cron_scheduler.read().clone();
    if let Some(mut sched) = sched_opt {
        sched.rebind_sender(Some(placeholder.submission_sender()));
        *agent.inner.cron_scheduler.write() = Some(sched.clone());
        let new_handle = sched.start(30);
        *agent.inner.cron_driver.lock() = Some(new_handle);
    } else {
        warn!("unbind_foreground: cron_scheduler 尚未 install,跳过 cron 切向");
    }

    Ok(())
}
