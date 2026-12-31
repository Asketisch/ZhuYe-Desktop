//! 计划自动展开与修订条、标题栏双击缩放、窗口级右侧栏跟手缩放、Todo 胶囊、本轮改动视觉区分与检查器用量合并回归测试。

use gpui_kit::{
    Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext, point, px,
};
use zhuye_protocol::event_msg::{
    EventMsg, PlanDraftUpdatedEvent, PlanReadyEvent, TokenCountEvent, ToolCallBeginEvent,
    ToolCallEndEvent,
};
use zhuye_protocol::{Event, PlanId, ToolOutput};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::{ToolCallStatus, Turn, TurnItem, TurnRunStatus};
use crate::stores::{AgentStoreHandle, DockTabKind, ShellUiHandle};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn plan_surfacing_opens_dock_and_composer_bar_never_clips_actions(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    settle(&mut vcx);

    // 1) 草稿到达：右侧 Dock 自动展开并切换至 Plan 标签
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-plan",
                    EventMsg::PlanDraftUpdated(PlanDraftUpdatedEvent {
                        draft_id: "draft-1".into(),
                        markdown: "# Draft Plan\n1. Read codebase".into(),
                        path: Some(std::path::PathBuf::from("/tmp/plan.md")),
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.dock_open, "收到 PlanDraftUpdated 后右侧 Dock 应自动打开");
        assert_eq!(su.active_tab_id, "tab-plan");
    });

    // 用户先切回 Inspector 后，终稿就绪（PlanReady）应再次自动弹出 Plan 面板，且输入条 4 个动作按钮全部落在输入卡内不裁切
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::Inspector, cx));
    settle(&mut vcx);
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-plan",
                    EventMsg::PlanReady(PlanReadyEvent {
                        plan_id: PlanId::new(),
                        markdown: "# 超长家族官网实施计划标题测试宽度不溢出\n\n详细计划内容".into(),
                        path: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.dock_open);
        assert_eq!(su.active_tab_id, "tab-plan");
    });

    let card = vcx
        .debug_bounds("comp-card-root")
        .expect("输入卡容器应可见");
    for btn_id in [
        "plan-bar-approve",
        "plan-bar-manual",
        "plan-bar-revise",
        "plan-bar-view",
    ] {
        let b = vcx
            .debug_bounds(btn_id)
            .unwrap_or_else(|| panic!("计划就绪横条应显示 `{btn_id}`"));
        assert!(
            b.right() <= card.right() + px(1.0),
            "`{btn_id}` 右边界 ({:?}) 不得被输入卡 ({:?}) 裁切",
            b.right(),
            card.right()
        );
    }

    // 2) 在流式运行中于输入框直接提交修订反馈：自动放行 Revise 并清空 pending_plan
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |ta, cx| {
                ta.set_value("请补充部署验证环节", window, cx);
            });
            comp.submit(window, cx);
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            store.read(cx).state().pending_plan().is_none(),
            "输入框提交修订意见应以 Revise 放行并清理挂起计划"
        );
    });
}

#[gpui_kit::test]
async fn titlebar_dblclick_and_smooth_window_wide_dock_resize(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1400.0), px(860.0)));
    vcx.update(|_, cx| {
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        ShellActions::update_with_prefs(cx, |s, prefs, cx| {
            s.dock_width = 400;
            s.dock_wide = true;
            if let Some(p) = prefs {
                s.commit_dock_width(p, cx);
            }
        });
    });
    settle(&mut vcx);

    // 1) 标题栏双拖拽区均挂接调试选择器且响应双击而不崩溃
    for id in ["titlebar-gutter-drag", "titlebar-center-drag"] {
        let b = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("标题栏拖拽区域 `{id}` 应存在"));
        vcx.simulate_event(MouseDownEvent {
            position: b.center(),
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
    }
    settle(&mut vcx);

    // 2) 从 dock_wide 激活态 (400+180=580) 向左大幅拖出右栏边界 90px 到聊天区内：
    // 不跳变到 400，且鼠标越过 dock 左边界仍跟手扩展至 670
    let resizer = vcx
        .debug_bounds("dock-resizer")
        .expect("右侧 Dock 分隔条应存在");
    let start_pos = resizer.center();
    vcx.simulate_mouse_down(start_pos, MouseButton::Left, Modifiers::default());
    let outside_left = point(start_pos.x - px(90.0), start_pos.y);
    vcx.simulate_mouse_move(outside_left, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(outside_left, MouseButton::Left, Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(!su.dock_wide, "手动拖拽后应取消 dock_wide");
        assert!(
            (665..=675).contains(&su.dock_width),
            "拖拽越出右栏仍应跟手扩宽到约 670px，实测 {}",
            su.dock_width
        );
        assert!(su.dock_resizing.is_none());
    });

    // 3) 双击分隔条恢复默认宽度
    let resizer2 = vcx.debug_bounds("dock-resizer").unwrap();
    vcx.simulate_event(MouseDownEvent {
        position: resizer2.center(),
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert_eq!(
            su.dock_width,
            crate::stores::preferences::PersistedShellUi::default().dock_width
        );
    });
}

#[gpui_kit::test]
async fn todo_capsule_turn_changes_distinction_and_inspector_usage_merge(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1440.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
        ShellActions::open_dock_tab(DockTabKind::Usage, cx);
    });
    settle(&mut vcx);

    // 1) Usage 并入检查器，打开检查器即可见用量摘要，启动器不再列出独立重复 Usage 项
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert_eq!(su.active_tab_id, "tab-inspector");
    });
    assert!(
        vcx.debug_bounds("inspector-usage-card").is_some(),
        "检查器概览内应直接包含用量面板"
    );
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::NewTab, cx));
    settle(&mut vcx);
    assert!(vcx.debug_bounds("launcher-inspector").is_some());
    assert!(
        vcx.debug_bounds("launcher-usage").is_none(),
        "右侧 Dock 新建页签启动器不应重复列出独立 Usage"
    );
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::Inspector, cx));

    // 2) 注入 TodoWrite、TokenCount 与带 diff 的编辑工具回合
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test()
                .set_loaded_session_id_for_test(Some("sess-ux".into()));
            let mut turn = Turn {
                id: "t-ux".into(),
                rollout_id: None,
                items: vec![TurnItem::UserText {
                    text: "完成 Todo 与本轮改动测试".into(),
                }],
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            };
            turn.items.push(TurnItem::ToolCall {
                tool_name: "Edit".into(),
                args_summary: "src/lib.rs".into(),
                call_id: "c-edit".into(),
                status: ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            });
            turn.items.push(TurnItem::ToolOutput {
                call_id: "c-edit".into(),
                text: "updated".into(),
                diff: Some("--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n".into()),
                path: Some("src/lib.rs".into()),
                is_error: false,
                child_id: None,
                elapsed_ms: Some(10),
            });
            s.state_mut_for_test().push_turn_for_test(turn);
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "t-ux",
                        EventMsg::ToolCallBegin(ToolCallBeginEvent {
                            call_id: "c-todo".into(),
                            tool_name: "TodoWrite".into(),
                            args: serde_json::json!({}),
                            child_id: None,
                        }),
                    ),
                    Event::new(
                        "t-ux",
                        EventMsg::ToolCallEnd(ToolCallEndEvent {
                            call_id: "c-todo".into(),
                            output: ToolOutput {
                                content: Vec::new(),
                                is_error: false,
                                metadata: serde_json::json!({
                                    "todos": [
                                        { "content": "调研代码", "status": "completed" },
                                        { "content": "实现 Todo 胶囊", "status": "in_progress", "activeForm": "实现 Todo 胶囊中" }
                                    ]
                                }),
                                elapsed_ms: 4,
                            },
                            is_error: false,
                            elapsed_ms: 4,
                            args: None,
                            child_id: None,
                            tool_name: None,
                        }),
                    ),
                    Event::new(
                        "t-ux",
                        EventMsg::TokenCount(TokenCountEvent {
                            input_tokens: 1200,
                            output_tokens: 340,
                            total_tokens: 1540,
                            cost_usd: Some(0.0123),
                            model: Some("openai/gpt-4o".into()),
                            ..TokenCountEvent::default()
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

    let capsule = vcx
        .debug_bounds("chat-todo-capsule")
        .expect("TodoWrite 执行后会话右上角应显示 Todo 胶囊");
    vcx.simulate_click(capsule.center(), Modifiers::default());
    settle(&mut vcx);
    let chat_root = vcx
        .debug_bounds("chat-view-root")
        .expect("chat-view-root bounds");
    let pop_bounds = vcx
        .debug_bounds("chat-todo-popover")
        .expect("点击右上角 Todo 胶囊应展开 Todo 清单");
    assert!(
        pop_bounds.origin.y >= capsule.bottom()
            && pop_bounds.origin.y <= chat_root.top() + px(80.0),
        "悬浮胶囊面板必须展开在会话顶部胶囊下方（而非底栏左下角）: capsule={capsule:?}, pop={pop_bounds:?}, chat={chat_root:?}"
    );
    assert!(
        pop_bounds.right() <= chat_root.right() + px(2.0)
            && pop_bounds.right() >= chat_root.right() - px(40.0),
        "悬浮胶囊面板必须贴合会话区域右上角: pop={pop_bounds:?}, chat={chat_root:?}"
    );
    assert!(
        pop_bounds.size.height > px(60.0),
        "悬浮胶囊面板高度不能被内层 Scrollable 折叠为 0: {pop_bounds:?}"
    );
    assert!(
        vcx.debug_bounds("inspector-todo-card").is_some(),
        "右侧检查器也应同步展示 Todo 清单"
    );
    assert!(
        vcx.debug_bounds("changes-card-t-ux").is_some(),
        "本轮改动卡应渲染为带 accent 区分容器的 changes-card"
    );
    let _ = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
}

#[gpui_kit::test]
async fn top_right_capsule_shows_plan_and_goal_status_and_opens_at_top_right(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    // 1) 计划模式 + Todo 场景：顶部展示 Plan/Todo 胶囊，展开后悬浮面板固定在会话右上角且含计划状态段
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-cap".into()));
            st.set_permission_mode_for_test("plan");
            st.set_plan_draft_for_test(Some(crate::stores::aux_types::PlanDraftState {
                draft_id: "d1".into(),
                markdown: "# 官网改造计划\n- 第一步".into(),
                path: None,
                updated_at: 1,
            }));
            st.push_todo_for_test(crate::stores::types::TodoItemState {
                content: "初始化项目".into(),
                status: crate::stores::types::TodoItemStatus::InProgress,
                active_form: None,
            });
            cx.notify();
        });
    });
    settle(&mut vcx);

    let chat_root = vcx
        .debug_bounds("chat-view-root")
        .expect("chat-view-root bounds");
    let todo_cap = vcx
        .debug_bounds("chat-todo-capsule")
        .expect("Plan + Todo 下应显示 Todo 胶囊");
    let plan_cap = vcx
        .debug_bounds("chat-plan-capsule")
        .expect("Plan 模式下右上角应显示计划状态胶囊");
    assert!(
        plan_cap.left() >= chat_root.center().x && plan_cap.top() <= chat_root.top() + px(44.0),
        "计划胶囊应位于会话右上角: plan={plan_cap:?}, chat={chat_root:?}"
    );
    vcx.simulate_click(todo_cap.center(), Modifiers::default());
    settle(&mut vcx);
    let pop = vcx
        .debug_bounds("chat-todo-popover")
        .expect("点击胶囊后应在右上角展开悬浮面板");
    assert!(
        pop.top() >= todo_cap.bottom()
            && pop.top() <= chat_root.top() + px(80.0)
            && pop.right() <= chat_root.right() + px(2.0)
            && pop.right() >= chat_root.right() - px(40.0),
        "悬浮胶囊展开面板必须固定于会话右上角: pop={pop:?}, cap={todo_cap:?}, chat={chat_root:?}"
    );
    assert!(
        vcx.debug_bounds("chat-pop-plan-section").is_some(),
        "处于计划模式时悬浮胶囊面板内应明确展示当前为「计划」状态"
    );

    // 2) 目标模式（即使无 Todo）场景：顶部展示「目标」状态胶囊，点击在会话右上角展开并支持直达目标页
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_permission_mode_for_test("auto");
            st.set_plan_draft_for_test(None);
            st.clear_todos_for_test();
            st.set_goal_active_for_test(true);
            let mut gs =
                zhuye_protocol::GoalState::new("完成静态站构建".to_string(), None, Some(50_000));
            gs.turn_count = 2;
            gs.tokens_used = 1500;
            s.set_goal_snapshot_for_test(Some(gs));
            cx.notify();
        });
    });
    settle(&mut vcx);

    // 保持打开态即应切为目标内容；先点击 Goal 胶囊关闭再点开以验证触发行为
    let goal_cap = vcx
        .debug_bounds("chat-goal-capsule")
        .expect("Goal 模式下会话右上角应显示「目标」状态胶囊");
    assert!(
        goal_cap.left() >= chat_root.center().x && goal_cap.top() <= chat_root.top() + px(44.0),
        "目标胶囊应位于会话右上角: goal={goal_cap:?}, chat={chat_root:?}"
    );
    assert!(
        vcx.debug_bounds("chat-pop-goal-section").is_some(),
        "处于目标模式时悬浮胶囊面板内应展示当前「目标」状态与进度"
    );
    vcx.simulate_click(goal_cap.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("chat-todo-popover").is_none(),
        "再次点击目标胶囊应收起悬浮面板"
    );
    vcx.simulate_click(goal_cap.center(), Modifiers::default());
    settle(&mut vcx);
    let pop_goal = vcx
        .debug_bounds("chat-todo-popover")
        .expect("点击目标胶囊应可在无 Todo 时展开目标悬浮面板");
    assert!(
        pop_goal.right() >= chat_root.right() - px(40.0)
            && pop_goal.top() <= chat_root.top() + px(80.0),
        "无 Todo 的 Goal 悬浮面板同样必须定位在会话右上角: {pop_goal:?}"
    );
    let open_goals = vcx
        .debug_bounds("todo-pop-open-goals")
        .expect("目标悬浮面板内应提供进入 Goals 页面入口");
    vcx.simulate_click(open_goals.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.update(|_, cx| {
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Goals);
    });
}
