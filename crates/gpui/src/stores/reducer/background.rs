//! 后台进程状态事件归约与唤醒回合标记辅助函数（`reducer` 私有实现）。

use zhuye_protocol::event_msg::{BackgroundTaskEvent, BackgroundTaskStatusMirror};

use super::{PendingToast, ReduceEffects};
use crate::stores::aux_types::{BackgroundTaskMirror, is_background_task_active};
use crate::stores::turns::append_item;
use crate::stores::types::{AgentState, ToastKind, TurnItem};

const MAX_FINISHED_BG_TASKS: usize = 12;

/// 归约单条 `EventMsg::BackgroundTaskUpdated`：按 `task_id` 就地更新或追加，并在非自动唤醒异常失败时发提示。
pub(super) fn apply_background_task_updated(
    state: &mut AgentState,
    ev: &BackgroundTaskEvent,
    effects: &mut ReduceEffects,
) {
    let next = BackgroundTaskMirror {
        task_id: ev.task_id.clone(),
        kind: ev.kind.clone(),
        command: ev.command.clone(),
        status: ev.status,
        exit_code: ev.exit_code,
        elapsed_ms: ev.elapsed_ms,
        output_preview: ev.output_preview.clone(),
        auto_wake: ev.auto_wake,
    };
    let prev = state
        .current
        .background_tasks
        .iter()
        .find(|t| t.task_id == ev.task_id)
        .map(|t| (t.status, t.auto_wake));
    let prev_status = prev.map(|(s, _)| s);
    let prev_auto_wake = prev.is_some_and(|(_, w)| w);
    if let Some(existing) = state
        .current
        .background_tasks
        .iter_mut()
        .find(|t| t.task_id == ev.task_id)
    {
        *existing = next;
    } else {
        state.current.background_tasks.push(next);
    }

    trim_finished_background_tasks(&mut state.current.background_tasks);

    // 主动终止此前活跃且启用 auto_wake 的后台任务后，引擎不会再发 bg-wake-*，
    // 需立即重检排空条件；Completed/Failed 则不得置位（防抢跑 bg-wake-* 或异常时误排空）。
    if ev.status == BackgroundTaskStatusMirror::Killed
        && prev_status.is_some_and(is_background_task_active)
        && prev_auto_wake
    {
        effects.drain_queue = true;
    }

    // 若后台进程非正常退出且未开启空闲自动唤醒（或已在关闭自动唤醒策略下），给出一次性失败提示。
    if ev.status == BackgroundTaskStatusMirror::Failed
        && prev_status != Some(BackgroundTaskStatusMirror::Failed)
        && !ev.auto_wake
    {
        let code_note = ev
            .exit_code
            .map(|c| format!(" (exit={c})"))
            .unwrap_or_default();
        effects.toasts.push(PendingToast::raw(
            ToastKind::Warn,
            format!("后台任务失败{code_note}: {}", ev.command),
        ));
    }
}

/// 若回合是由引擎空闲自动唤醒（`bg-wake-*`）或 `/goal` 续行（`goal-cont-*`）触发，向回合顶部追加说明项。
pub(super) fn maybe_append_background_wake_note(state: &mut AgentState, event_id: &str) {
    let note = if event_id.starts_with("bg-wake-") {
        "后台进程已结束，已自动唤醒会话继续执行"
    } else if event_id.starts_with("goal-cont-") {
        "Goal 校验未通过，自动进入下一轮继续执行"
    } else {
        return;
    };
    append_item(
        &mut state.current.turns,
        event_id,
        TurnItem::SystemNote {
            text: note.to_string(),
        },
    );
}

fn trim_finished_background_tasks(tasks: &mut Vec<BackgroundTaskMirror>) {
    let finished_count = tasks
        .iter()
        .filter(|t| !is_background_task_active(t.status))
        .count();
    if finished_count <= MAX_FINISHED_BG_TASKS {
        return;
    }
    let mut to_remove = finished_count - MAX_FINISHED_BG_TASKS;
    tasks.retain(|t| {
        if to_remove > 0 && !is_background_task_active(t.status) {
            to_remove -= 1;
            false
        } else {
            true
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::{Event, EventMsg};

    #[test]
    fn reducer_upserts_background_task_and_trims_old_finished() {
        let mut state = AgentState::new();
        for idx in 0..15 {
            let mut effects = ReduceEffects::default();
            apply_background_task_updated(
                &mut state,
                &BackgroundTaskEvent {
                    task_id: format!("bg-{idx}"),
                    kind: "bash".into(),
                    command: format!("cmd {idx}"),
                    status: BackgroundTaskStatusMirror::Completed,
                    exit_code: Some(0),
                    elapsed_ms: 100,
                    output_preview: None,
                    auto_wake: true,
                },
                &mut effects,
            );
        }
        assert_eq!(state.background_tasks().len(), MAX_FINISHED_BG_TASKS);
        assert_eq!(state.background_tasks().first().unwrap().task_id, "bg-3");

        let mut effects = ReduceEffects::default();
        let ev = Event::new(
            "bg-wake-123",
            EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
                task_id: "bg-active".into(),
                kind: "bash".into(),
                command: "cargo check".into(),
                status: BackgroundTaskStatusMirror::Failed,
                exit_code: Some(101),
                elapsed_ms: 500,
                output_preview: Some("error: boom".into()),
                auto_wake: false,
            }),
        );
        let eff = super::super::reduce_event(&mut state, &ev);
        assert_eq!(eff.toasts.len(), 1);
        assert!(state.background_tasks().iter().any(|t| {
            t.task_id == "bg-active" && t.status == BackgroundTaskStatusMirror::Failed
        }));
        let _ = &mut effects;
    }
}
