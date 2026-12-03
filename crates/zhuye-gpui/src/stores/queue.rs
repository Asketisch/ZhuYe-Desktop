//! 会话隔离发送队列与派生态选择器（对齐 `selectors.ts` & `queue.ts`）。

use zhuye_protocol::UserInputItem;

use crate::stores::types::{AgentState, QueuedMessage, TurnRunStatus, now_ms};

/// 判断当前会话是否存在正在运行中的 Turn。
pub fn select_is_turn_running(state: &AgentState) -> bool {
    state
        .turns
        .iter()
        .any(|t| t.status == TurnRunStatus::Streaming)
}

/// 判断是否存在阻塞队列排空的挂起交互（审批 / 提问 / 输入 / 计划）。
pub fn select_has_pending_interaction(state: &AgentState) -> bool {
    !state.pending_approvals.is_empty()
        || !state.pending_questions.is_empty()
        || !state.pending_ask_user.is_empty()
        || state.pending_plan.is_some()
        || !state.pending_elicitations.is_empty()
}

/// 判断是否存在需要整体顶替输入框的交互表单（审批 / 多选 / 文本询问 / MCP 表单）；
/// `pending_plan` 由输入框内置 `PlanApprovalBar` 与右侧 `PlanDock` 承接，不隐藏输入框。
pub fn select_has_blocking_form_takeover(state: &AgentState) -> bool {
    !state.pending_approvals.is_empty()
        || !state.pending_questions.is_empty()
        || !state.pending_ask_user.is_empty()
        || !state.pending_elicitations.is_empty()
}

/// 取仅属于当前激活会话（含旧无绑定项）的排队消息切片。
pub fn select_queued_for_active_session(state: &AgentState) -> Vec<&QueuedMessage> {
    let active = state.loaded_session_id.as_deref();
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
        session_id: state.loaded_session_id.clone(),
    });
    id
}

/// 弹出当前激活会话队首的待发送消息（用于回合结束或中断后的自动排空）。
pub fn pop_next_for_active_session(state: &mut AgentState) -> Option<QueuedMessage> {
    let active = state.loaded_session_id.as_deref();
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
