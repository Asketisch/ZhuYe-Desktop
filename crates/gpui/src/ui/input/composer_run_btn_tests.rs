//! Composer 停止 ↔ 播放继续 Goal 按钮与排队等待原因渲染测试。

use gpui_kit::{TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services::sessions::PersistedGoalRecord;
use zhuye_protocol::event_msg::{
    BackgroundTaskEvent, BackgroundTaskStatusMirror, TurnCompleteEvent, TurnStartedEvent,
    TurnStatus,
};
use zhuye_protocol::{Event, EventMsg, GoalState, GoalStatus, TokenUsage, TurnId, UserInputItem};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::queue::enqueue_message;
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn stop_button_switches_to_play_for_unfinished_goal_and_holds_during_continuation(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1200.0), px(800.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    // 1. 回合运行中 → 显示停止按钮，不显示播放按钮。
    vcx.update(|_, cx| {
        NavController::open_session("sess-play-stop", cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-play-stop".into(), &[], &agent, cx);
            s.ingest_foreground_batch(
                &[Event::new(
                    "t1",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id: TurnId::new(),
                        user_message_id: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("comp-stop").is_some());
    assert!(vcx.debug_bounds("comp-resume-goal").is_none());

    // 2. TurnComplete(has_pending_continuation=true) 轮间 → 保持停止按钮，不闪变为播放。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "t1",
                    EventMsg::TurnComplete(TurnCompleteEvent {
                        turn_id: TurnId::new(),
                        usage: TokenUsage::default(),
                        status: TurnStatus::Success,
                        has_pending_continuation: true,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("comp-stop").is_some(),
        "awaiting_continuation 轮间应维持停止按钮防闪烁"
    );
    assert!(vcx.debug_bounds("comp-resume-goal").is_none());

    // 3. Goal 暂停/可恢复未完成态 → 切换为播放按钮并渲染排队条。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_goal_active(false, true, cx);
            s.set_recoverable_goal(
                Some(PersistedGoalRecord {
                    state: {
                        let mut g = GoalState::new("完成迁移", None, None);
                        g.status = GoalStatus::Paused;
                        g
                    },
                    stop_code: Some("UserInterrupt".into()),
                    stop_reason: None,
                    resumable: true,
                    updated_at: chrono::Utc::now(),
                }),
                cx,
            );
            enqueue_message(
                s.state_mut_for_test(),
                "queued after pause",
                vec![UserInputItem::Text {
                    text: "queued after pause".into(),
                }],
                None,
            );
        });
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("comp-stop").is_none());
    assert!(
        vcx.debug_bounds("comp-resume-goal").is_some(),
        "Goal 未结束且暂停时，停止槽位必须变为可播放继续按钮"
    );
    assert!(vcx.debug_bounds("queued-strip").is_some());

    // 4. 已挂载 Goal 空闲但无后台命令 → 显示播放继续按钮；启动 auto_wake 后台命令后隐藏播放按钮。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_recoverable_goal(None, cx);
            s.set_goal_active(true, false, cx);
        });
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("comp-resume-goal").is_some(),
        "已挂载但空闲的 Goal 应展示播放继续按钮"
    );

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "bg-1",
                    EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
                        task_id: "bg-1".into(),
                        kind: "bash".into(),
                        command: "cargo test".into(),
                        status: BackgroundTaskStatusMirror::Running,
                        exit_code: None,
                        elapsed_ms: 10,
                        output_preview: None,
                        auto_wake: true,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("comp-resume-goal").is_none(),
        "正在等待 auto_wake 后台命令期间不应误显播放按钮"
    );
}
