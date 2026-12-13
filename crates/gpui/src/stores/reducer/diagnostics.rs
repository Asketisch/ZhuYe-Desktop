//! 流恢复、缓存保温、任务树预算与工作区变更摘要归约辅助（`reducer` 私有实现）。

use zhuye_protocol::event_msg::{
    CacheWarmingEvent, StreamRecoveryEvent, TaskBudgetSnapshotEvent, WorkspaceChangesEvent,
};

use super::{PendingToast, ReduceEffects};
use crate::stores::types::{AgentState, ToastKind};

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
