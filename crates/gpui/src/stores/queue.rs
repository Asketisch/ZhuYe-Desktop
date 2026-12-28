//! 会话隔离发送队列与派生态选择器（对齐 `selectors.ts` & `queue.ts`）。

use zhuye_protocol::UserInputItem;

use crate::stores::types::{AgentState, QueuedMessage, TurnRunStatus, now_ms};

/// 判断当前会话是否存在正在运行中的 Turn。
pub fn select_is_turn_running(state: &AgentState) -> bool {
    state
        .current
        .turns
        .iter()
        .any(|t| t.status == TurnRunStatus::Streaming)
}

/// 判断是否存在阻塞队列排空的挂起交互（审批 / 提问 / 输入 / MCP 征询 / 计划）。
pub fn select_has_pending_interaction(state: &AgentState) -> bool {
    state.has_pending_interaction()
}

/// 判断是否存在需要整体顶替输入框的交互表单（审批 / 多选 / 文本询问 / MCP 表单）；
/// `pending_plan` 由输入框内置 `PlanApprovalBar` 与右侧 `PlanDock` 承接，不隐藏输入框。
pub fn select_has_blocking_form_takeover(state: &AgentState) -> bool {
    state.has_blocking_takeover()
}

/// 取仅属于当前激活会话（含旧无绑定项）的排队消息切片。
pub fn select_queued_for_active_session(state: &AgentState) -> Vec<&QueuedMessage> {
    let active = state.current.loaded_session_id.as_deref();
    state
        .queued_messages
        .iter()
        .filter(|m| m.session_id.as_deref() == active)
        .collect()
}

/// 将用户消息打上所属会话戳后追加进发送队列。
pub fn enqueue_message(
    state: &mut AgentState,
    preview: impl Into<String>,
    items: Vec<UserInputItem>,
    workspace: Option<String>,
) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    state.queued_messages.push(QueuedMessage {
        id: id.clone(),
        preview: preview.into(),
        items,
        enqueued_at: now_ms(),
        workspace,
        session_id: state.current.loaded_session_id.clone(),
    });
    id
}

/// 弹出当前激活会话队首的待发送消息（用于回合结束或中断后的自动排空）。
pub fn pop_next_for_active_session(state: &mut AgentState) -> Option<QueuedMessage> {
    let active = state.current.loaded_session_id.as_deref();
    let idx = state
        .queued_messages
        .iter()
        .position(|m| m.session_id.as_deref() == active)?;
    Some(state.queued_messages.remove(idx))
}

/// 按消息 ID 删除一条排队消息。
pub fn remove_queued_message(state: &mut AgentState, id: &str) -> bool {
    let before = state.queued_messages.len();
    state.queued_messages.retain(|m| m.id != id);
    state.queued_messages.len() != before
}

/// 跨回合延后自动排空的原因（驱动排空门控与排队条文案）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueDeferReason {
    /// 活跃 Goal 模式尚未结束（下一轮将由 `goal-cont-*` 自动续跑）。
    GoalActive,
    /// Goal 异常终止或被中断，仍处于可恢复未完成态（留在队列等待人工处理）。
    GoalUnfinished,
    /// 存在启用了 `auto_wake` 的活跃后台命令（完成后将自动唤醒 `bg-wake-*`）。
    BackgroundTask,
    /// 引擎在 `TurnComplete` 明确宣告仍有待执行的自动续跑回合。
    AwaitingContinuation,
    /// 同时存在 Goal（活跃或未完成）与活跃 `auto_wake` 后台命令。
    GoalAndBackgroundTask,
}

/// 阻止消息队列立即自动排空的完整原因（按优先级判定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueHoldReason {
    /// 当前存在流式运行中的回合。
    TurnRunning,
    /// 存在待用户应答的挂起交互。
    PendingInteraction,
    /// 存在跨回合等待或未结束的 Goal。
    Deferred(QueueDeferReason),
}

/// 判断是否存在可恢复且尚未完成的 Goal 断点（`Complete` 或显式放弃不算未完成）。
pub fn select_has_recoverable_unfinished_goal(state: &AgentState) -> bool {
    state
        .current
        .recoverable_goal
        .as_ref()
        .is_some_and(|r| r.resumable && r.state.status != zhuye_protocol::GoalStatus::Complete)
}

/// 判断当前会话是否处于活跃目标模式；仅存在历史/暂停 `recoverable_goal` 断点时返回 `false`。
pub fn select_is_goal_blocking_queue(
    state: &AgentState,
    goal_snapshot: Option<&zhuye_protocol::GoalState>,
) -> bool {
    match goal_snapshot {
        Some(snapshot) => snapshot.status == zhuye_protocol::GoalStatus::Active,
        None => state.current.goal_active,
    }
}

/// 判断是否存在启用 `auto_wake` 且尚未进入终态的后台命令/进程任务。
///
/// `auto_wake == false` 的任务不会唤醒新回合，不得阻塞用户消息队列。
pub fn select_has_auto_wake_background_task(state: &AgentState) -> bool {
    state
        .current
        .background_tasks
        .iter()
        .any(|t| t.auto_wake && crate::stores::aux_types::is_background_task_active(t.status))
}

/// 判断输入框直接提交新消息是否应自动入队。
///
/// 仅在回合运行中、等待引擎确认的自动续跑或等待 `auto_wake` 后台命令时自动入队；
/// 避免误伤从 `/goals` 启动未发首轮、或仅恢复/暂停 Goal 时的用户手动输入。
pub fn select_should_auto_enqueue_submit(state: &AgentState) -> bool {
    select_is_turn_running(state)
        || state.current.awaiting_continuation
        || select_has_auto_wake_background_task(state)
}

/// 计算跨回合等待原因（供 `queue_strip` 与排空门控共用单一事实源）。
pub fn select_queue_defer_reason(
    state: &AgentState,
    goal_snapshot: Option<&zhuye_protocol::GoalState>,
) -> Option<QueueDeferReason> {
    let goal_active = select_is_goal_blocking_queue(state, goal_snapshot);
    let goal_unfinished =
        !goal_active && goal_snapshot.is_none() && select_has_recoverable_unfinished_goal(state);
    let bg = select_has_auto_wake_background_task(state);
    match (
        goal_active,
        goal_unfinished,
        bg,
        state.current.awaiting_continuation,
    ) {
        (true, _, true, _) | (_, true, true, _) => Some(QueueDeferReason::GoalAndBackgroundTask),
        (true, _, false, _) => Some(QueueDeferReason::GoalActive),
        (false, true, false, _) => Some(QueueDeferReason::GoalUnfinished),
        (false, false, true, _) => Some(QueueDeferReason::BackgroundTask),
        (false, false, false, true) => Some(QueueDeferReason::AwaitingContinuation),
        (false, false, false, false) => None,
    }
}

/// 统一判定当前会话消息队列是否必须暂停自动排空；返回 `None` 时允许弹出队首发送。
pub fn select_queue_hold_reason(
    state: &AgentState,
    goal_snapshot: Option<&zhuye_protocol::GoalState>,
) -> Option<QueueHoldReason> {
    if select_is_turn_running(state) {
        return Some(QueueHoldReason::TurnRunning);
    }
    if select_has_pending_interaction(state) {
        return Some(QueueHoldReason::PendingInteraction);
    }
    select_queue_defer_reason(state, goal_snapshot).map(QueueHoldReason::Deferred)
}

/// 更新一条排队消息正文及预览文本。
pub fn edit_queued_message(
    state: &mut AgentState,
    id: &str,
    next_preview: String,
    next_items: Vec<UserInputItem>,
) -> bool {
    let Some(entry) = state.queued_messages.iter_mut().find(|m| m.id == id) else {
        return false;
    };
    entry.preview = next_preview;
    entry.items = next_items;
    true
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
