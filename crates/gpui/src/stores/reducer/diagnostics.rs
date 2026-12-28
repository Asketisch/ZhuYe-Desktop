//! 流恢复、缓存保温、任务树预算与工作区变更摘要归约辅助（`reducer` 私有实现）。

use zhuye_protocol::EVENT_ID_NONE;
use zhuye_protocol::event_msg::{
    CacheWarmingEvent, StreamRecoveryEvent, TaskBudgetSnapshotEvent, ToolExecutionCancelEvent,
    WorkspaceChangesEvent,
};

use super::{PendingToast, ReduceEffects};
use crate::stores::types::{
    AgentState, Toast, ToastKind, ToolCallStatus, TurnItem, TurnRunStatus, now_ms,
};

/// 记录最近一次缓存保温事件状态。
pub(super) fn apply_cache_warming(state: &mut AgentState, ev: &CacheWarmingEvent) {
    state.current.cache_warming = Some(ev.clone());
}

/// 记录流锚点恢复进度并在恢复启动时派发显著 Toast 提醒。
pub(super) fn apply_stream_recovery(
    state: &mut AgentState,
    ev: &StreamRecoveryEvent,
    started: bool,
    effects: &mut ReduceEffects,
) {
    state.current.stream_recovery = Some(ev.clone());
    if started {
        effects.toasts.push(PendingToast::key(
            ToastKind::Info,
            "stream.recoveryStarted",
            vec![
                ("attempt", ev.attempt.to_string()),
                ("reason", ev.reason_code.clone()),
            ],
        ));
    }
}

/// 记录当前任务树预算使用与估算快照。
pub(super) fn apply_task_budget(state: &mut AgentState, ev: &TaskBudgetSnapshotEvent) {
    state.current.task_budget = Some(ev.clone());
}

/// 流恢复后工具调用结果不确定时记录待国际化系统提示与 Toast 告警。
pub(super) fn apply_tool_execution_uncertain(
    turn_id: &str,
    tool_name: &str,
    call_id: &str,
    effects: &mut ReduceEffects,
) {
    let vars = vec![
        ("tool", tool_name.to_string()),
        ("call_id", call_id.to_string()),
    ];
    effects.toasts.push(PendingToast::key(
        ToastKind::Warn,
        "stream.toolUncertain",
        vars.clone(),
    ));
    effects.system_notes.push(super::PendingSystemNote {
        turn_id: turn_id.to_string(),
        i18n_key: "stream.toolUncertain",
        vars,
    });
}

/// 合并工作区变更与显式交付物摘要（保留最近 50 轮）。
pub(super) fn apply_workspace_changes(state: &mut AgentState, ev: &WorkspaceChangesEvent) {
    if let Some(existing) = state
        .current
        .workspace_changes
        .iter_mut()
        .find(|cur| cur.turn_id == ev.turn_id)
    {
        *existing = ev.clone();
    } else {
        state.current.workspace_changes.push(ev.clone());
        if state.current.workspace_changes.len() > 50 {
            let excess = state.current.workspace_changes.len() - 50;
            state.current.workspace_changes.drain(0..excess);
        }
    }
}

/// 取消尚未结束的远端/挂起工具调用状态。
pub(super) fn apply_tool_execution_cancel(state: &mut AgentState, ev: &ToolExecutionCancelEvent) {
    for turn in state.current.turns.iter_mut().rev() {
        for item in turn.items.iter_mut().rev() {
            if let TurnItem::ToolCall {
                call_id, status, ..
            } = item
                && call_id == &ev.call_id
                && *status == ToolCallStatus::Running
            {
                *status = ToolCallStatus::Error;
                return;
            }
        }
    }
}

pub(super) fn resolve_turn_key(
    state: &AgentState,
    event_id: &str,
    rollout_id: Option<&str>,
) -> String {
    if !event_id.is_empty() && state.current.turns.iter().any(|t| t.id == event_id) {
        return event_id.to_string();
    }
    if let Some(rid) = rollout_id
        && let Some(found) = state
            .current
            .turns
            .iter()
            .rev()
            .find(|t| t.rollout_id.as_deref() == Some(rid) || t.id == rid)
    {
        return found.id.clone();
    }
    event_id.to_string()
}

pub(super) fn resolve_active_turn_id(state: &AgentState, event_id: &str) -> String {
    if !event_id.is_empty() && event_id != EVENT_ID_NONE {
        return event_id.to_string();
    }
    state
        .current
        .turns
        .last()
        .map(|t| t.id.clone())
        .unwrap_or_else(|| "__system__".to_string())
}

pub(super) fn resolve_existing_or_empty_turn(state: &AgentState, event_id: &str) -> String {
    if !event_id.is_empty() && event_id != EVENT_ID_NONE {
        return event_id.to_string();
    }
    state
        .current
        .turns
        .iter()
        .rev()
        .find(|t| t.status == TurnRunStatus::Streaming)
        .map(|t| t.id.clone())
        .unwrap_or_default()
}

/// 将收集到的 Toast 追加进状态（仅保留最近 5 条，避免瞬时堆叠溢出）。
pub fn push_toast(state: &mut AgentState, kind: ToastKind, message: String) {
    state.toasts.push(Toast {
        id: uuid::Uuid::new_v4().to_string(),
        kind,
        message,
        created_at: now_ms(),
    });
    if state.toasts.len() > 5 {
        let excess = state.toasts.len() - 5;
        state.toasts.drain(0..excess);
    }
}

/// 当运行时把排队/途中注入消息真正并入模型上下文时向用户弹出反馈 Toast。
pub(super) fn apply_steer_drained(
    ev: &zhuye_protocol::event_msg::SteerDrainedEvent,
    effects: &mut ReduceEffects,
) {
    if ev.drained_count > 0 {
        effects.toasts.push(PendingToast::key(
            ToastKind::Info,
            "toast.steerInjected",
            vec![("count", ev.drained_count.to_string())],
        ));
    }
    if ev.dropped_count > 0 {
        effects.toasts.push(PendingToast::key(
            ToastKind::Warn,
            "toast.steerDropped",
            vec![("count", ev.dropped_count.to_string())],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steer_drained_emits_injected_and_dropped_toasts() {
        let mut effects = ReduceEffects::default();
        let ev = zhuye_protocol::event_msg::SteerDrainedEvent {
            turn_id: zhuye_protocol::TurnId::new(),
            boundary: "step_boundary".into(),
            drained_count: 2,
            dropped_count: 1,
        };
        apply_steer_drained(&ev, &mut effects);
        assert_eq!(effects.toasts.len(), 2);
        assert_eq!(effects.toasts[0].i18n_key, Some("toast.steerInjected"));
        assert_eq!(effects.toasts[0].kind, ToastKind::Info);
        assert_eq!(effects.toasts[1].i18n_key, Some("toast.steerDropped"));
        assert_eq!(effects.toasts[1].kind, ToastKind::Warn);
    }
}
