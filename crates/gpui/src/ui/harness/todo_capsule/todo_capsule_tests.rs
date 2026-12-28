//! 悬浮工作区胶囊面板的多分节折叠、全部折叠与点按按钮/Esc 收起隐藏 UI 回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::event_msg::{
    ErrorEvent, EventMsg, SubagentRunStateMirror, SubagentStatusSnapshot, TokenUsage,
    TurnCompleteEvent, TurnStartedEvent, TurnStatus,
};
use zhuye_protocol::{Event, TurnId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::{
    TodoItemState, TodoItemStatus, ToolCallStatus, Turn, TurnItem, TurnRunStatus,
};
use crate::stores::{AgentStoreHandle, PreferencesStore, ShellUiHandle};
use crate::ui::nav::NavController;
use crate::ui::primitives::{subagent_state_badge_spec, theme, tr};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn workspace_capsule_supports_section_collapse_fold_all_and_hide_button(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1380.0), px(880.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);

    // 1) 初始默认隐藏；点击右上角「工作区面板」按钮即可展开（即使仅有环境信息）
    assert!(vcx.debug_bounds("chat-todo-popover").is_none());
    let toggle = vcx
        .debug_bounds("chat-capsule-toggle")
        .expect("会话顶栏右上角应始终展示工作区胶囊开关按钮");
    vcx.simulate_click(toggle.center(), Modifiers::default());
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("chat-todo-popover").is_some(),
        "点击工作区胶囊按钮应展开右上角悬浮胶囊"
    );
    assert!(
        vcx.debug_bounds("chat-pop-env-section").is_some(),
        "展开态即使暂无 Todo 也应展示环境信息分节"
    );
    vcx.read(|cx| {
        assert!(cx.global::<ShellUiHandle>().0.read(cx).capsule_open);
        assert!(
            cx.global::<PreferencesStore>()
                .snapshot()
                .shell_ui
                .capsule_open
        );
    });

    // 2) 注入分支/变更/进度/子代理/交付物，验证各分节独立折叠与「全部折叠」
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let chat = vcx.read(|cx| shell.read(cx).chat.clone());
    vcx.update(|_, cx| {
        chat.update(cx, |v, cx| {
            v.git_branch = Some("rust_frontend_rewrite_gpui".into());
            v.git_summary = Some((12, 3));
            cx.notify();
        });
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-cap-fold".into()));
            st.clear_todos_for_test();
            st.push_todo_for_test(TodoItemState {
                content: "整理胶囊区域".into(),
                status: TodoItemStatus::InProgress,
                active_form: None,
            });
            st.set_subagents_status_for_test(Some(vec![SubagentStatusSnapshot {
                child_id: "sub-audit-1".into(),
                role: "审计子代理".into(),
                state: SubagentRunStateMirror::Running,
                started_at: chrono::Utc::now(),
                finished_at: None,
                iteration: 1,
                current_tool: None,
                total_tokens: 128,
                last_event: None,
            }]));
            st.push_turn_for_test(Turn {
                id: "t-deliv".into(),
                rollout_id: None,
                items: vec![
                    TurnItem::UserText {
                        text: "生成交付物".into(),
                    },
                    TurnItem::ToolCall {
                        tool_name: "Edit".into(),
                        args_summary: "src/capsule.rs".into(),
                        call_id: "c1".into(),
                        status: ToolCallStatus::Done,
                        child_id: None,
                        args_stream: None,
                        output_stream: None,
                    },
                    TurnItem::ToolOutput {
                        call_id: "c1".into(),
                        text: "ok".into(),
                        diff: Some(
                            "--- a/src/capsule.rs\n+++ b/src/capsule.rs\n@@ -1 +1 @@\n-a\n+b\n"
                                .into(),
                        ),
                        path: Some("src/capsule.rs".into()),
                        is_error: false,
                        child_id: None,
                        elapsed_ms: Some(5),
                    },
                ],
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            });
            cx.notify();
        });
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("todo-pop-review-diff").is_some());
    assert!(vcx.debug_bounds("chat-pop-todo-section").is_some());
    assert!(vcx.debug_bounds("todo-pop-open-subagents").is_some());
    assert!(vcx.debug_bounds("chat-pop-deliverables-section").is_some());

    // 单击环境信息分节标题折叠该分节，其它分节保持展开
    let env_toggle = vcx
        .debug_bounds("chat-pop-env-toggle")
        .expect("env section toggle bounds");
    vcx.simulate_click(env_toggle.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("todo-pop-review-diff").is_none(),
        "折叠环境信息后操作按钮应随主体收起"
    );
    assert!(
        vcx.debug_bounds("todo-pop-open-subagents").is_some(),
        "折叠单个分节不应误折起 Subagents 分节"
    );

    // 再次点击环境信息标题应恢复展开
    let env_toggle = vcx
        .debug_bounds("chat-pop-env-toggle")
        .expect("env toggle bounds");
    vcx.simulate_click(env_toggle.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("todo-pop-review-diff").is_some());

    // 点击「全部折叠」应同时折叠所有分节，再点恢复全部展开
    let deliv_open_h = vcx
        .debug_bounds("chat-pop-deliverables-section")
        .expect("deliverables open bounds")
        .size
        .height;
    let fold_all = vcx
        .debug_bounds("chat-pop-collapse-all")
        .expect("collapse-all button bounds");
    vcx.simulate_click(fold_all.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("todo-pop-review-diff").is_none());
    assert!(vcx.debug_bounds("todo-pop-open-subagents").is_none());
    let deliv_folded_h = vcx
        .debug_bounds("chat-pop-deliverables-section")
        .expect("deliverables folded bounds")
        .size
        .height;
    assert!(
        deliv_folded_h < deliv_open_h,
        "全部折叠后交付物分节高度应明显收窄: open={deliv_open_h:?}, folded={deliv_folded_h:?}"
    );

    let fold_all = vcx
        .debug_bounds("chat-pop-collapse-all")
        .expect("expand-all button bounds");
    vcx.simulate_click(fold_all.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("todo-pop-review-diff").is_some());

    // 3) 点按浮层头部「收起隐藏」按钮应彻底隐藏悬浮胶囊，并同步状态
    let hide_btn = vcx
        .debug_bounds("chat-pop-hide")
        .expect("悬浮胶囊面板应提供显式收起隐藏按钮");
    vcx.simulate_click(hide_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("chat-todo-popover").is_none(),
        "点击收起隐藏按钮后悬浮胶囊面板必须完全隐藏"
    );
    vcx.read(|cx| {
        assert!(!cx.global::<ShellUiHandle>().0.read(cx).capsule_open);
        assert!(
            !cx.global::<PreferencesStore>()
                .snapshot()
                .shell_ui
                .capsule_open
        );
    });

    // 4) 再次点击顶栏按钮展开后，再点顶栏按钮（或按 Esc）同样可收起隐藏
    let toggle = vcx
        .debug_bounds("chat-capsule-toggle")
        .expect("toggle bounds");
    vcx.simulate_click(toggle.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("chat-todo-popover").is_some());

    vcx.simulate_click(toggle.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("chat-todo-popover").is_none());

    // 打开后按 Escape 也可隐藏
    vcx.simulate_click(toggle.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("chat-todo-popover").is_some());
    vcx.simulate_keystrokes("escape");
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("chat-todo-popover").is_none(),
        "按 Esc 应可关闭右上角悬浮胶囊面板"
    );
}

#[gpui_kit::test]
async fn subagent_badges_goal_sync_and_aborted_turn_notice_behave_consistently(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1380.0), px(880.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);

    // 1) 子代理四态语义徽章在 Cancelled / Failed 时不得退回显示为“已完成 / Done”
    vcx.read(|cx| {
        let t = theme(cx);
        let (k_run, _, _) = subagent_state_badge_spec(SubagentRunStateMirror::Running, false, &t);
        let (k_done, _, _) = subagent_state_badge_spec(SubagentRunStateMirror::Completed, true, &t);
        let (k_cancel, _, _) =
            subagent_state_badge_spec(SubagentRunStateMirror::Cancelled, false, &t);
        let (k_fail, _, _) = subagent_state_badge_spec(SubagentRunStateMirror::Failed, false, &t);
        assert_eq!(k_run, "common.running");
        assert_eq!(k_done, "harness.lanes.done");
        assert_eq!(k_cancel, "harness.lanes.cancelled");
        assert_eq!(k_fail, "harness.lanes.failed");
        assert_ne!(tr(k_cancel, cx), tr("harness.lanes.done", cx));
        assert_ne!(tr(k_fail, cx), tr("harness.lanes.done", cx));
        assert_eq!(
            tr("chat.turn.abortedHint", cx),
            "本轮在完成前已中止，输出可能不完整。"
        );
    });

    // 2) goal-cont-* 自动续行会在 Turn 顶部插入系统说明，且 TurnComplete + 无 snapshot 会清理 goal_active
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-goal-aborted-ui".into(), &[], &agent, cx);
            s.set_goal_active(true, false, cx);
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "goal-cont-1",
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id: TurnId::new(),
                            user_message_id: None,
                        }),
                    ),
                    Event::new(
                        "goal-cont-1",
                        EventMsg::TurnComplete(TurnCompleteEvent {
                            turn_id: TurnId::new(),
                            usage: TokenUsage::default(),
                            status: TurnStatus::Success,
                            has_pending_continuation: false,
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
            let st = s.state_mut_for_test();
            st.push_turn_for_test(Turn {
                id: "t-aborted".into(),
                rollout_id: Some("t-aborted".into()),
                items: vec![TurnItem::AssistantText {
                    text: "partial response".into(),
                    streaming: false,
                }],
                status: TurnRunStatus::Aborted,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            });
            cx.notify();
        });
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let s = store.read(cx);
        assert!(
            !s.state().goal_active(),
            "TurnComplete 后若引擎已无 goal_snapshot，前端 goal_active 应同步清理"
        );
        let cont_turn = s
            .state()
            .turns()
            .iter()
            .find(|t| t.id == "goal-cont-1")
            .expect("goal-cont turn should exist");
        assert!(cont_turn.items.iter().any(|it| matches!(
            it,
            TurnItem::SystemNote { text } if text.contains("Goal")
        )));
    });
    assert!(
        vcx.debug_bounds("turn-aborted-notice-t-aborted").is_some(),
        "Aborted 回合应渲染明确的中止提示条"
    );

    // 3) 收到 GOAL_BUDGET_EXCEEDED / GOAL_BLOCKED / GOAL_NO_PROGRESS 时即使无 TurnComplete 也会刷新并清理 goal_active，
    //    同时在对话消息中保留具体错误说明
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_goal_active(true, false, cx);
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "sub-goal-budget",
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id: TurnId::new(),
                            user_message_id: None,
                        }),
                    ),
                    Event::new(
                        "sub-goal-budget",
                        EventMsg::Error(ErrorEvent {
                            code: "GOAL_BUDGET_EXCEEDED".into(),
                            message: "Goal 有效 token 消耗已达预算上限（160000 / 150000），已停止自动续跑".into(),
                            details: None,
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let s = store.read(cx);
        assert!(
            !s.state().goal_active(),
            "收到 GOAL_BUDGET_EXCEEDED 后若引擎已退出 Goal，前端 goal_active 必须同步清零"
        );
        let budget_turn = s
            .state()
            .turns()
            .iter()
            .find(|t| t.id == "sub-goal-budget")
            .expect("goal budget error turn should exist");
        assert!(budget_turn.items.iter().any(|it| matches!(
            it,
            TurnItem::Error { code, .. } if code == "GOAL_BUDGET_EXCEEDED"
        )));
    });
}
