//! 消息队列跨回合等待、Goal 异常保留、解除阻塞排空与人工直发测试。

use gpui_kit::{AppContext as _, TestAppContext};
use zhuye_desktop_host::services::sessions::PersistedGoalRecord;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::{
    AbortReason, BackgroundTaskEvent, BackgroundTaskStatusMirror, ErrorEvent, TurnAbortedEvent,
    TurnCompleteEvent, TurnStartedEvent, TurnStatus,
};
use zhuye_protocol::{Event, EventMsg, GoalState, GoalStatus, TokenUsage, TurnId, UserInputItem};

use super::{
    QueueDeferReason, QueueHoldReason, enqueue_message, select_has_auto_wake_background_task,
    select_queue_defer_reason, select_queue_hold_reason, select_should_auto_enqueue_submit,
};
use crate::stores::AgentStore;
use crate::stores::aux_types::BackgroundTaskMirror;
use crate::stores::types::{AgentState, TurnRunStatus};

fn sample_goal(status: GoalStatus) -> GoalState {
    let mut g = GoalState::new("完成全部重构并过测试", None, Some(100_000));
    g.status = status;
    g
}

fn sample_recoverable(status: GoalStatus, stop_code: &str, resumable: bool) -> PersistedGoalRecord {
    PersistedGoalRecord {
        state: sample_goal(status),
        stop_code: Some(stop_code.into()),
        stop_reason: Some("test stop".into()),
        resumable,
        updated_at: chrono::Utc::now(),
    }
}

fn sample_bg(
    id: &str,
    status: BackgroundTaskStatusMirror,
    auto_wake: bool,
) -> BackgroundTaskMirror {
    BackgroundTaskMirror {
        task_id: id.into(),
        kind: "bash".into(),
        command: format!("cmd-{id}"),
        status,
        exit_code: None,
        elapsed_ms: 100,
        output_preview: None,
        auto_wake,
    }
}

fn text_item(text: &str) -> Vec<UserInputItem> {
    vec![UserInputItem::Text {
        text: text.to_string(),
    }]
}

#[test]
fn selector_truth_table_covers_goal_bg_continuation_and_recoverable() {
    let mut st = AgentState::new();
    assert_eq!(select_queue_defer_reason(&st, None), None);
    assert_eq!(select_queue_hold_reason(&st, None), None);
    assert!(!select_should_auto_enqueue_submit(&st));

    // auto_wake=false 的活跃后台命令不得阻塞队列也不得触发自动入队。
    st.current.background_tasks.push(sample_bg(
        "bg-silent",
        BackgroundTaskStatusMirror::Running,
        false,
    ));
    assert!(!select_has_auto_wake_background_task(&st));
    assert_eq!(select_queue_hold_reason(&st, None), None);
    assert!(!select_should_auto_enqueue_submit(&st));

    // auto_wake=true 的活跃后台命令同时阻塞排空并触发自动入队。
    st.current.background_tasks.push(sample_bg(
        "bg-wake",
        BackgroundTaskStatusMirror::Running,
        true,
    ));
    assert_eq!(
        select_queue_defer_reason(&st, None),
        Some(QueueDeferReason::BackgroundTask)
    );
    assert!(select_should_auto_enqueue_submit(&st));

    // 仅挂载 GoalActive（无 awaiting_continuation 且无后台命令）阻塞排空，但不误伤直接输入。
    st.current.background_tasks.clear();
    let active_goal = sample_goal(GoalStatus::Active);
    assert_eq!(
        select_queue_defer_reason(&st, Some(&active_goal)),
        Some(QueueDeferReason::GoalActive)
    );
    assert!(!select_should_auto_enqueue_submit(&st));

    // awaiting_continuation=true 时既阻塞排空也自动入队。
    st.current.awaiting_continuation = true;
    assert_eq!(
        select_queue_defer_reason(&st, None),
        Some(QueueDeferReason::AwaitingContinuation)
    );
    assert!(select_should_auto_enqueue_submit(&st));

    // Goal 终态 Complete 快照不阻塞。
    st.current.awaiting_continuation = false;
    let done_goal = sample_goal(GoalStatus::Complete);
    assert_eq!(select_queue_defer_reason(&st, Some(&done_goal)), None);

    // 可恢复未完成断点（非 Complete 且 resumable=true）阻塞排空，但不阻塞用户新发消息。
    st.current.recoverable_goal = Some(sample_recoverable(
        GoalStatus::Blocked,
        "GOAL_BLOCKED",
        true,
    ));
    assert_eq!(
        select_queue_defer_reason(&st, None),
        Some(QueueDeferReason::GoalUnfinished)
    );
    assert!(!select_should_auto_enqueue_submit(&st));

    // 同时存在未完成 Goal 与 auto_wake 后台命令时返回组合原因。
    st.current
        .background_tasks
        .push(sample_bg("bg-2", BackgroundTaskStatusMirror::Pending, true));
    assert_eq!(
        select_queue_defer_reason(&st, None),
        Some(QueueDeferReason::GoalAndBackgroundTask)
    );

    // 运行中与挂起交互优先级高于跨回合等待。
    assert_eq!(
        select_queue_hold_reason(&st, None),
        Some(QueueHoldReason::Deferred(
            QueueDeferReason::GoalAndBackgroundTask
        ))
    );
}

fn setup_test_env(
    cx: &mut gpui_kit::App,
) -> (
    MinimalAgent,
    crate::app::HostRuntime,
    gpui_kit::Entity<AgentStore>,
) {
    let agent = MinimalAgent::new_empty_isolated();
    let rt = crate::app::HostRuntime::boot_for_test(agent.clone(), cx).expect("boot host for test");
    let store = cx.new(|_| AgentStore::new());
    (agent, rt, store)
}

fn ts_ev(sub_id: &str) -> Event {
    Event::new(
        sub_id,
        EventMsg::TurnStarted(TurnStartedEvent {
            turn_id: TurnId::new(),
            user_message_id: None,
        }),
    )
}

fn tc_ev(sub_id: &str, status: TurnStatus, has_pending_continuation: bool) -> Event {
    Event::new(
        sub_id,
        EventMsg::TurnComplete(TurnCompleteEvent {
            turn_id: TurnId::new(),
            usage: TokenUsage::default(),
            status,
            has_pending_continuation,
        }),
    )
}

fn bg_ev(
    task_id: &str,
    command: &str,
    status: BackgroundTaskStatusMirror,
    exit_code: Option<i32>,
    elapsed_ms: u64,
    auto_wake: bool,
) -> Event {
    Event::new(
        task_id,
        EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
            task_id: task_id.into(),
            kind: "bash".into(),
            command: command.into(),
            status,
            exit_code,
            elapsed_ms,
            output_preview: None,
            auto_wake,
        }),
    )
}

#[gpui_kit::test]
fn non_goal_turn_complete_drains_but_abort_and_budget_hold_queue(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (agent, _rt, store) = setup_test_env(cx);

        // 1. 非 Goal 正常完成（has_pending_continuation=false）应立即弹出并派发队首。
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-normal".into(), &[], &agent, cx);
            enqueue_message(
                s.state_mut_for_test(),
                "follow-up-1",
                text_item("follow-up-1"),
                None,
            );
            s.ingest_foreground_batch(
                &[ts_ev("t1"), tc_ev("t1", TurnStatus::Success, false)],
                false,
                &agent,
                cx,
            );
            assert!(
                s.state().queued_messages().is_empty(),
                "非 Goal 正常完成后应立即排空队列"
            );
        });

        // 2. TurnAborted（中断 / 报错）不得排空队列，应留在队列。
        store.update(cx, |s, cx| {
            enqueue_message(
                s.state_mut_for_test(),
                "hold-on-abort",
                text_item("hold-on-abort"),
                None,
            );
            s.ingest_foreground_batch(
                &[
                    ts_ev("t2"),
                    Event::new(
                        "t2",
                        EventMsg::TurnAborted(TurnAbortedEvent {
                            turn_id: TurnId::new(),
                            reason: AbortReason::UserInterrupt,
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);
            assert_eq!(s.state().queued_messages()[0].preview, "hold-on-abort");

            // 3. TurnComplete(TokenBudgetExceeded) 同样保留队列。
            s.ingest_foreground_batch(
                &[
                    ts_ev("t3"),
                    tc_ev("t3", TurnStatus::TokenBudgetExceeded, false),
                ],
                false,
                &agent,
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);
        });
    });
}

#[gpui_kit::test]
fn continuation_goal_error_and_exit_drain_behave_correctly(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (agent, _rt, store) = setup_test_env(cx);

        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-goal".into(), &[], &agent, cx);
            enqueue_message(
                s.state_mut_for_test(),
                "after-goal",
                text_item("after-goal"),
                None,
            );

            // TurnComplete(has_pending_continuation=true) 拦截排空，新输入自动入队。
            s.ingest_foreground_batch(&[tc_ev("t1", TurnStatus::Success, true)], false, &agent, cx);
            assert!(s.state().awaiting_continuation());
            assert_eq!(s.state().queued_messages().len(), 1);

            s.submit_user_input(
                "queued-during-gap".into(),
                text_item("queued-during-gap"),
                None,
                None,
                agent.clone(),
                cx,
            );
            assert_eq!(
                s.state().queued_messages().len(),
                2,
                "awaiting_continuation 窗口内新输入应自动入队"
            );

            // 同批出现 GOAL_BLOCKED 错误 + TurnComplete 必须双保险保留队列。
            s.ingest_foreground_batch(
                &[
                    ts_ev("goal-cont-2"),
                    Event::new(
                        "goal-cont-2",
                        EventMsg::Error(ErrorEvent {
                            code: "GOAL_BLOCKED".into(),
                            message: "blocked".into(),
                            details: None,
                        }),
                    ),
                    tc_ev("goal-cont-2", TurnStatus::Success, false),
                ],
                false,
                &agent,
                cx,
            );
            assert!(!s.state().awaiting_continuation());
            assert_eq!(
                s.state().queued_messages().len(),
                2,
                "Goal 异常终止后排队消息必须留在队列"
            );

            // 决策 2：手动退出 Goal 立即弹出队首。
            s.complete_goal_exit(&agent, cx);
            assert_eq!(s.state().queued_messages().len(), 1);
            assert_eq!(s.state().queued_messages()[0].preview, "queued-during-gap");

            // 决策 2：结束上述派发回合后，可恢复断点仍会阻塞排空；放弃断点后立即弹出剩余消息。
            for t in &mut s.state_mut_for_test().current.turns {
                t.status = TurnRunStatus::Done;
            }
            s.set_recoverable_goal(
                Some(sample_recoverable(
                    GoalStatus::Paused,
                    "UserInterrupt",
                    true,
                )),
                cx,
            );
            s.try_drain_queued_message(&agent, cx);
            assert_eq!(s.state().queued_messages().len(), 1);
            s.clear_recoverable_goal_and_drain(&agent, cx);
            assert!(s.state().queued_messages().is_empty());
        });
    });
}

#[gpui_kit::test]
fn background_tasks_defer_until_bg_wake_finishes_or_killed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let (agent, _rt, store) = setup_test_env(cx);

        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-bg".into(), &[], &agent, cx);
            // 启动两个 auto_wake 后台命令，Turn 1 结束后应留队。
            s.ingest_foreground_batch(
                &[
                    bg_ev(
                        "bg-1",
                        "cargo test",
                        BackgroundTaskStatusMirror::Running,
                        None,
                        10,
                        true,
                    ),
                    bg_ev(
                        "bg-2",
                        "cargo clippy",
                        BackgroundTaskStatusMirror::Running,
                        None,
                        10,
                        true,
                    ),
                    tc_ev("t1", TurnStatus::Success, false),
                ],
                false,
                &agent,
                cx,
            );
            // 等待后台命令期间直接提交的新消息自动入队。
            s.submit_user_input(
                "after-bg".into(),
                text_item("after-bg"),
                None,
                None,
                agent.clone(),
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);

            // bg-1 完成但不得抢跑 bg-wake-*。
            s.ingest_foreground_batch(
                &[bg_ev(
                    "bg-1",
                    "cargo test",
                    BackgroundTaskStatusMirror::Completed,
                    Some(0),
                    100,
                    true,
                )],
                false,
                &agent,
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);

            // bg-wake-1 完成但 bg-2 仍在运行，继续等待。
            s.ingest_foreground_batch(
                &[tc_ev("bg-wake-1", TurnStatus::Success, false)],
                false,
                &agent,
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);

            // 人工「立即注入」在空闲阻塞态下必须直发而非重入队。
            enqueue_message(
                s.state_mut_for_test(),
                "manual-now",
                text_item("manual-now"),
                None,
            );
            let manual_id = s.state().queued_messages()[1].id.clone();
            s.steer_now_from_queue(
                &manual_id,
                "manual-now".into(),
                text_item("manual-now"),
                None,
                agent.clone(),
                cx,
            );
            assert_eq!(s.state().queued_messages().len(), 1);
            assert_eq!(s.state().queued_messages()[0].preview, "after-bg");

            // 确保手动发送产出的临时回合收尾后，用户 Kill 最后一个活跃 auto_wake 任务立即排空 after-bg。
            for t in &mut s.state_mut_for_test().current.turns {
                t.status = TurnRunStatus::Done;
            }
            s.ingest_foreground_batch(
                &[bg_ev(
                    "bg-2",
                    "cargo clippy",
                    BackgroundTaskStatusMirror::Killed,
                    None,
                    200,
                    false,
                )],
                false,
                &agent,
                cx,
            );
            assert!(
                s.state().queued_messages().is_empty(),
                "Kill 最后一个活跃 auto_wake 后台命令后应立即排空队列"
            );
        });
    });
}
