//! 长会话滚轮/滚动条置顶、旧版截断说明横幅，以及 Chat/胶囊/Goals 页 Goal 断点恢复端到端测试。

use gpui_kit::{
    Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::sessions::{BindSessionOutput, PersistedGoalRecord};
use zhuye_protocol::{
    GoalState, GoalStatus, MessageRole, RolloutRecord, ThreadId, ToolExecutionPhase, TurnId,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::types::{Turn, TurnItem, TurnRunStatus};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在控件 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

fn setup_with_free_model(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::Entity<crate::ui::HarnessAppShell>,
    VisualTestContext,
    ThreadId,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let ws = tempfile::tempdir().expect("temp ws").keep();
    rt.agent.set_workspace(ws);
    let mut cfg = zhuye_config::ZhuyeConfig::default();
    cfg.active.group = Some("g-free".into());
    cfg.model_group
        .push(zhuye_config::schema::ModelGroupSection {
            id: "g-free".into(),
            endpoint: "openai".into(),
            api_key: Some("sk-test-goal".into()),
            model: Some("free-model".into()),
            ..Default::default()
        });
    let sid = ThreadId::new();
    rt.block_on(async {
        rt.agent.set_cfg_for_test(cfg);
        rt.agent.install_agent_thread().await;
        services::sessions::bind_session(&rt.agent, sid)
            .await
            .expect("bind session");
    });
    (shell, vcx, sid)
}

fn tall_turn(idx: usize) -> Turn {
    let body = (0..8)
        .map(|l| {
            format!(
                "第 {idx} 轮消息第 {l} 段正文：用于验证超长会话可无阻滞地从最底部滚回到最顶部。"
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    Turn {
        id: format!("turn-{idx}"),
        rollout_id: None,
        items: vec![
            TurnItem::UserText {
                text: if idx == 0 {
                    "顶部首条用户输入：请审阅 docs 全部文档".into()
                } else {
                    format!("用户补充提问 #{idx}")
                },
            },
            TurnItem::AssistantText {
                text: body,
                streaming: false,
            },
        ],
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    }
}

#[gpui_kit::test]
async fn tall_session_scrolls_to_exact_top_via_wheel_and_scrollbar_drag_without_snapping(
    cx: &mut TestAppContext,
) {
    let (shell, mut vcx, _) = setup_with_free_model(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-tall".into()));
            st.set_turns_for_test((0..28).map(tall_turn).collect());
            cx.notify();
        });
    });
    settle(&mut vcx);

    let msgs = vcx.read(|cx| shell.read(cx).chat.read(cx).messages.clone());
    let (off0, max0) = vcx.read(|cx| {
        let m = msgs.read(cx);
        (
            m.scroll_handle().offset().y,
            m.scroll_handle().max_offset().y,
        )
    });
    assert!(max0 > px(1200.0), "超长会话 max_offset 应足够大: {max0:?}");
    assert!(off0 <= -max0 + px(1.0), "初始应停在最底部: {off0:?}");

    // 1. 持续向上滚轮直至精确到达顶部 y = 0.0。
    let list_bounds = vcx
        .debug_bounds("zhuye-message-list")
        .expect("应存在消息列表");
    for _ in 0..40 {
        let cur_y = vcx.read(|cx| msgs.read(cx).scroll_handle().offset().y);
        if cur_y >= px(-0.5) {
            break;
        }
        vcx.simulate_event(ScrollEvent {
            position: list_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(500.0))),
            ..Default::default()
        });
        settle(&mut vcx);
    }
    vcx.read(|cx| {
        let m = msgs.read(cx);
        assert!(
            m.scroll_handle().offset().y >= px(-0.5),
            "滚轮上滑必须能直达最顶部 (offset.y ~= 0)，实际 {:?}",
            m.scroll_handle().offset().y
        );
        assert!(!m.is_following_bottom(), "在顶部查看时必须退出吸底模式");
    });
    assert!(
        vcx.debug_bounds("chat-scroll-to-bottom").is_some(),
        "滚到顶部后应保留一键回底浮钮"
    );

    // 2. 即使此时内部 `goal-cont-*` 回合到达，也不得把视口拽离顶部。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test().push_turn_for_test(Turn {
                id: "goal-cont-99".into(),
                rollout_id: None,
                items: vec![TurnItem::SystemNote {
                    text: "Goal 自动续跑".into(),
                }],
                status: TurnRunStatus::Streaming,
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
        let off = msgs.read(cx).scroll_handle().offset().y;
        assert!(
            off >= px(-0.5),
            "在顶部期间收到 goal-cont 内部回合不得抢底，实际 offset={off:?}"
        );
    });

    // 3. 点击回到底部后再尝试从右缘滚动条滑块拖向顶部，也应能离开底部大幅上滚。
    click(&mut vcx, "chat-scroll-to-bottom");
    vcx.read(|cx| {
        let m = msgs.read(cx);
        assert!(m.is_following_bottom());
        assert!(m.scroll_handle().offset().y <= -m.scroll_handle().max_offset().y + px(2.0));
    });

    let wrap_bounds = vcx
        .debug_bounds("zhuye-message-list")
        .expect("应存在滚动区域");
    let bar_x = wrap_bounds.right() - px(6.0);
    let thumb_bottom_y = wrap_bounds.bottom() - px(10.0);
    let track_top_y = wrap_bounds.top() + px(10.0);
    vcx.simulate_mouse_move(point(bar_x, thumb_bottom_y), None, Modifiers::default());
    vcx.simulate_mouse_down(
        point(bar_x, thumb_bottom_y),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_move(
        point(bar_x, track_top_y),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        point(bar_x, track_top_y),
        MouseButton::Left,
        Modifiers::default(),
    );
    settle(&mut vcx);

    vcx.read(|cx| {
        let m = msgs.read(cx);
        let off = m.scroll_handle().offset().y;
        let max = m.scroll_handle().max_offset().y;
        assert!(!m.is_following_bottom(), "拖动滚动条上移后必须解除吸底");
        assert!(
            off > -max * 0.25,
            "拖动滚动条到顶端附近应大幅靠近顶部: off={off:?}, max={max:?}"
        );
    });
}

#[gpui_kit::test]
async fn truncated_legacy_session_shows_top_notice_and_goal_resume_controls(
    cx: &mut TestAppContext,
) {
    let (_shell, mut vcx, sid) = setup_with_free_model(cx);
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    let turn_mid = TurnId::new();
    let legacy_records = vec![
        RolloutRecord::SessionMeta {
            session_id: sid,
            model: "free-model".into(),
            started_at: chrono::Utc::now(),
            workspace: None,
            parent_session_id: None,
        },
        RolloutRecord::PromptSelectionChanged { selection: None },
        RolloutRecord::ToolExecution {
            session_id: sid,
            turn_id: turn_mid,
            call_id: "c-legacy".into(),
            tool_name: "read_file".into(),
            phase: ToolExecutionPhase::Started,
            is_error: None,
            at: chrono::Utc::now(),
        },
        RolloutRecord::Message {
            turn_id: turn_mid,
            role: MessageRole::Assistant,
            content: serde_json::json!("已从第 5 轮中断位置接续展示（早期记录被旧版截断）。"),
        },
    ];
    let mut paused_state = GoalState::new(
        "仔细阅读 @docs 目录下的全部文档，查出不一致并修复",
        Some("bash scripts/check.sh".into()),
        Some(120_000),
    );
    paused_state.status = GoalStatus::Paused;
    paused_state.turn_count = 7;
    paused_state.tokens_used = 18_500;
    let rec = PersistedGoalRecord {
        state: paused_state,
        stop_code: Some("PROVIDER_ERROR".into()),
        stop_reason: Some("404 model removed".into()),
        resumable: true,
        updated_at: chrono::Utc::now(),
    };

    vcx.update(|_, cx| {
        NavController::open_session(sid.to_string(), cx);
        store.update(cx, |s, cx| {
            s.complete_session_bind(
                sid.to_string(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: Some(rec.clone()),
                    ..Default::default()
                },
                &legacy_records,
                &rt.agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    // 1. 截断横幅 + 聊天恢复横幅 + 顶部暂停态 Goal 胶囊必须同时呈现。
    assert!(
        vcx.debug_bounds("chat-history-truncated-banner").is_some(),
        "旧版截断会话顶部应显示早期记录轮转清除提示条"
    );
    assert!(
        vcx.debug_bounds("chat-goal-resume-banner").is_some(),
        "未完成的目标模式应在输入框上方展示一键恢复横幅"
    );
    assert!(vcx.debug_bounds("chat-goal-resume-continue").is_some());
    assert!(vcx.debug_bounds("chat-goal-resume-only").is_some());
    assert!(vcx.debug_bounds("chat-goal-dismiss").is_some());
    assert!(vcx.debug_bounds("chat-goal-capsule").is_some());

    // 2. 点击「放弃」会立刻消除横幅与胶囊。
    click(&mut vcx, "chat-goal-dismiss");
    for _ in 0..20 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(10)).await });
        settle(&mut vcx);
        if vcx.debug_bounds("chat-goal-resume-banner").is_none() {
            break;
        }
    }
    assert!(vcx.debug_bounds("chat-goal-resume-banner").is_none());
    assert!(vcx.debug_bounds("chat-goal-capsule").is_none());

    // 3. 重新注入断点后点击「仅恢复目标」：后台原地挂载保留了 turn_count=7 与 tokens_used=18_500 的活跃 GoalController。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_recoverable_goal(Some(rec.clone()), cx);
        });
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("chat-goal-resume-only").is_some());

    click(&mut vcx, "chat-goal-resume-only");
    for _ in 0..30 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(10)).await });
        settle(&mut vcx);
        if services::agent::goal_snapshot(&rt.agent).is_some() {
            break;
        }
    }

    let restored = services::agent::goal_snapshot(&rt.agent).expect("应恢复活跃 GoalSnapshot");
    assert_eq!(restored.turn_count, 7);
    assert_eq!(restored.tokens_used, 18_500);
    assert_eq!(restored.status, GoalStatus::Active);
    assert!(vcx.debug_bounds("chat-goal-resume-banner").is_none());
}

#[gpui_kit::test]
async fn capsule_popover_and_goals_page_resume_paused_goal(cx: &mut TestAppContext) {
    let (_shell, mut vcx, sid) = setup_with_free_model(cx);
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    let mut blocked_state = GoalState::new("完成遗留模块整理", None, None);
    blocked_state.status = GoalStatus::Blocked;
    blocked_state.turn_count = 4;
    blocked_state.tokens_used = 9000;
    let rec = PersistedGoalRecord {
        state: blocked_state,
        stop_code: Some("GOAL_BLOCKED".into()),
        stop_reason: Some("upstream timeout".into()),
        resumable: true,
        updated_at: chrono::Utc::now(),
    };

    vcx.update(|_, cx| {
        NavController::open_session(sid.to_string(), cx);
        store.update(cx, |s, cx| {
            s.complete_session_bind(
                sid.to_string(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: Some(rec.clone()),
                    ..Default::default()
                },
                &[],
                &rt.agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    // 1. 打开右上角胶囊浮层：应见到恢复按钮并能直接触发恢复。
    click(&mut vcx, "chat-goal-capsule");
    assert!(
        vcx.debug_bounds("todo-pop-resume-goal-only").is_some(),
        "悬浮胶囊应为已停下的 Goal 渲染恢复动作按钮"
    );
    click(&mut vcx, "todo-pop-resume-goal-only");
    for _ in 0..30 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(10)).await });
        settle(&mut vcx);
        if services::agent::goal_snapshot(&rt.agent).is_some() {
            break;
        }
    }
    assert_eq!(
        services::agent::goal_snapshot(&rt.agent)
            .expect("胶囊应恢复 Goal")
            .turn_count,
        4
    );

    // 2. 切回未恢复状态并进入 Goals 页：验证可恢复卡片与按钮正常渲染并可触发恢复。
    rt.block_on(async {
        let _ = services::agent::exit_goal_mode(&rt.agent).await;
    });
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.set_goal_active(false, true, cx);
            s.set_recoverable_goal(Some(rec.clone()), cx);
        });
        NavController::navigate(NavRoute::Goals, cx);
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("goals-recoverable-card").is_some());
    assert!(vcx.debug_bounds("goals-resume-only").is_some());

    click(&mut vcx, "goals-resume-only");
    for _ in 0..30 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(10)).await });
        settle(&mut vcx);
        if services::agent::goal_snapshot(&rt.agent).is_some() {
            break;
        }
    }
    let final_snap = services::agent::goal_snapshot(&rt.agent).expect("Goals 页应恢复 Goal");
    assert_eq!(final_snap.turn_count, 4);
    assert_eq!(final_snap.tokens_used, 9000);
}
