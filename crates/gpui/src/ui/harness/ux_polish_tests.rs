//! 右侧检查器可关闭与末页签收起、Plan/Todo 实时同步胶囊与检查器、设置键顶栏归位、模型左侧剩余上下文与 Toast 自动关闭回归测试。

use std::time::Duration;

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::event_msg::{
    EventMsg, PlanReadyEvent, TokenCountEvent, ToolCallBeginEvent, ToolCallEndEvent,
    TurnStartedEvent,
};
use zhuye_protocol::{Event, PlanId, ToolOutput};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::TodoItemStatus;
use crate::stores::{AgentStoreHandle, DockTabKind, ShellUiHandle};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::primitives::ToastDispatch;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn inspector_can_close_and_closing_last_tab_closes_dock_and_toggle_opens_new_tab(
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
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("zhuye-right-dock").is_some());
    assert!(
        vcx.debug_bounds("dock-tab-close-tab-inspector").is_some(),
        "检查器页签必须渲染关闭按钮"
    );

    // 关闭除检查器外的其他已开页签，直到仅剩检查器为最后一个右侧栏页签
    let extra_ids: Vec<String> = vcx.read(|cx| {
        cx.global::<ShellUiHandle>()
            .0
            .read(cx)
            .open_tabs
            .iter()
            .filter(|t| t.id != "tab-inspector")
            .map(|t| t.id.clone())
            .collect()
    });
    for tid in extra_ids {
        let sel: &'static str = Box::leak(format!("dock-tab-close-{tid}").into_boxed_str());
        let btn = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("应存在关闭按钮 `{sel}`"));
        vcx.simulate_click(btn.center(), Modifiers::default());
        settle(&mut vcx);
    }

    // 关闭最后一个页签（检查器）后，右侧栏必须自动关闭
    let insp_close = vcx
        .debug_bounds("dock-tab-close-tab-inspector")
        .expect("检查器关闭按钮应仍可见");
    vcx.simulate_click(insp_close.center(), Modifiers::default());
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("zhuye-right-dock").is_none(),
        "关闭最后一个右侧栏页签后，右侧栏必须随之关闭"
    );
    vcx.read(|cx| {
        let shell_ui = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(!shell_ui.dock_open);
        assert!(shell_ui.open_tabs.is_empty());
    });

    // 通过顶栏 Dock 开关重新打开时，应打开空白「新标签页」而非强行打开检查器
    let dock_toggle = vcx
        .debug_bounds("titlebar-dock")
        .expect("顶栏 Dock 开关应存在");
    vcx.simulate_click(dock_toggle.center(), Modifiers::default());
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("zhuye-right-dock").is_some(),
        "再次打开 Dock 后右侧栏应展开"
    );
    assert!(
        vcx.debug_bounds("dock-tab-kind-new-tab").is_some(),
        "空页签状态重新打开右侧栏时应默认显示「新标签页」"
    );
    assert!(
        vcx.debug_bounds("dock-tab-kind-inspector").is_none(),
        "空页签状态重新打开右侧栏时不应自动打开检查器"
    );
    assert!(vcx.debug_bounds("dock-launcher").is_some());

    // 在「新标签页」点击检查器卡片后应原位替换为检查器页签
    let insp_card = vcx
        .debug_bounds("launcher-inspector")
        .expect("新标签页应展示检查器卡片");
    vcx.simulate_click(insp_card.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("dock-tab-kind-inspector").is_some());
    assert!(
        vcx.debug_bounds("dock-tab-kind-new-tab").is_none(),
        "选择面板后应原位替换当前空白新标签页"
    );
}

#[gpui_kit::test]
async fn plan_and_todowrite_update_both_capsule_and_inspector_live(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    // 1) Plan 阶段若产出 Markdown 复选框步骤，胶囊与已挂载检查器应同步可见
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test()
                .set_loaded_session_id_for_test(Some("sess-plan-todo".into()));
            s.ingest_foreground_batch(
                &[Event::new(
                    "turn-plan",
                    EventMsg::PlanReady(PlanReadyEvent {
                        plan_id: PlanId::new(),
                        markdown: "# 实施计划\n- [ ] 设计状态同步\n- [x] 检查事件归约".into(),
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
    assert!(
        vcx.debug_bounds("chat-todo-capsule").is_some(),
        "Plan 写出任务复选框后顶部 Todo 胶囊应显示"
    );
    vcx.read(|cx| {
        assert_eq!(
            store.read(cx).state().plan_steps().len(),
            2,
            "PlanReady Markdown 复选框应同步写入 plan_steps"
        );
    });
    // 从自动弹出的 Plan 切回检查器后，检查器也应展示同步后的任务清单
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::Inspector, cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("inspector-todo-card").is_some(),
        "Plan 写出任务复选框后检查器 Todo 卡片应实时刷新"
    );

    // 2) 保持在检查器页签（不重新切 tab），即使 ToolCallBegin 与 ToolCallEnd 跨 turn_id 到达，TodoWrite 也必须同步更新胶囊与检查器
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "turn-begin",
                        EventMsg::ToolCallBegin(ToolCallBeginEvent {
                            call_id: "c-tw-cross".into(),
                            tool_name: "TodoWrite".into(),
                            args: serde_json::json!({}),
                            child_id: None,
                        }),
                    ),
                    Event::new(
                        "turn-end",
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id: zhuye_protocol::TurnId::new(),
                            user_message_id: None,
                        }),
                    ),
                    Event::new(
                        "turn-end",
                        EventMsg::ToolCallEnd(ToolCallEndEvent {
                            call_id: "c-tw-cross".into(),
                            output: ToolOutput {
                                content: Vec::new(),
                                is_error: false,
                                metadata: serde_json::json!({
                                    "todos": [
                                        { "content": "步骤一", "status": "completed" },
                                        { "content": "步骤二", "status": "in_progress" },
                                        { "content": "步骤三", "status": "pending" }
                                    ]
                                }),
                                elapsed_ms: 2,
                            },
                            is_error: false,
                            elapsed_ms: 2,
                            args: None,
                            child_id: None,
                            tool_name: None,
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
        let todos = store.read(cx).state().todos();
        assert_eq!(
            todos.len(),
            3,
            "跨 turn ToolCallEnd 必须完成 TodoWrite 同步"
        );
        assert_eq!(todos[0].status, TodoItemStatus::Completed);
        assert_eq!(todos[1].status, TodoItemStatus::InProgress);
    });
    assert!(
        vcx.debug_bounds("chat-todo-capsule").is_some(),
        "TodoWrite 更新后胶囊必须继续显示并刷新"
    );
    assert!(
        vcx.debug_bounds("inspector-todo-card").is_some(),
        "TodoWrite 更新后检查器内 Todo 清单必须实时刷新（无需切 tab）"
    );

    // 3) 展开悬浮胶囊后再推一次 TodoWrite，胶囊展开态与检查器同步保持更新
    let cap = vcx.debug_bounds("chat-todo-capsule").expect("capsule");
    vcx.simulate_click(cap.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "turn-end",
                    EventMsg::ToolCallEnd(ToolCallEndEvent {
                        call_id: "c-tw-lag".into(),
                        output: ToolOutput {
                            content: vec![zhuye_protocol::ContentBlock::Text {
                                text: "Wrote 3 todos.".into(),
                            }],
                            is_error: false,
                            metadata: serde_json::json!({
                                "todos": [
                                    { "content": "步骤一", "status": "completed" },
                                    { "content": "步骤二", "status": "completed" },
                                    { "content": "步骤三", "status": "in_progress" }
                                ]
                            }),
                            elapsed_ms: 1,
                        },
                        is_error: false,
                        elapsed_ms: 1,
                        args: None,
                        child_id: None,
                        tool_name: None,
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
        let completed = store
            .read(cx)
            .state()
            .todos()
            .iter()
            .filter(|t| t.status == TodoItemStatus::Completed)
            .count();
        assert_eq!(completed, 2, "缺失 Begin 兜底亦应同步最新 TodoWrite 状态");
    });
    assert!(vcx.debug_bounds("chat-todo-popover").is_some());
    assert!(vcx.debug_bounds("inspector-todo-card").is_some());
}

#[gpui_kit::test]
async fn settings_moved_to_titlebar_and_context_remaining_left_of_model(cx: &mut TestAppContext) {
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
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-ctx".into()));
            st.set_context_window_size_for_test(Some(100_000));
            s.ingest_foreground_batch(
                &[Event::new(
                    "t-ctx",
                    EventMsg::TokenCount(TokenCountEvent {
                        input_tokens: 25_000,
                        output_tokens: 5_000,
                        total_tokens: 30_000,
                        model: Some("openai/gpt-4o".into()),
                        ..TokenCountEvent::default()
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    // 1) 气泡按钮旁的 head-settings 已移除，设置入口位于窗口顶部标题栏右侧
    assert!(
        vcx.debug_bounds("head-settings").is_none(),
        "气泡开关旁的设置按钮应已移除"
    );
    let title_set = vcx
        .debug_bounds("titlebar-settings")
        .expect("顶栏右侧应显示设置按钮 titlebar-settings");
    assert!(
        title_set.top() <= px(38.0),
        "设置按钮必须位于窗口顶部标题栏: {title_set:?}"
    );

    // 2) 左下角底栏不再渲染上下文仪表，剩余数据紧贴模型选择胶囊左侧
    assert!(
        vcx.debug_bounds("statusbar-context-gauge").is_none(),
        "左下角状态栏不得再显示上下文仪表"
    );
    assert!(
        vcx.debug_bounds("statusbar-ctx-ring").is_none(),
        "左下角状态栏不得再显示上下文环形图"
    );
    let ctx_b = vcx
        .debug_bounds("comp-context-remaining")
        .expect("模型左侧应渲染上下文剩余容量指示器");
    let model_b = vcx.debug_bounds("pick-model").expect("模型选择胶囊应存在");
    assert!(
        ctx_b.right() <= model_b.left() + px(1.0)
            && (ctx_b.center().y - model_b.center().y).abs() <= px(6.0),
        "上下文剩余数据必须位于模型左侧同行: ctx={ctx_b:?}, model={model_b:?}"
    );
    assert!(
        ctx_b.size.width <= px(28.0),
        "模型左侧应只保留紧凑光圈而非完整文字标签: ctx={ctx_b:?}"
    );

    // 点击光圈可打开检查器，并在检查器概览内查看完整剩余容量信息
    vcx.simulate_click(ctx_b.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("zhuye-right-dock").is_some(),
        "点击上下文光圈应打开右侧检查器"
    );
    assert!(
        vcx.debug_bounds("inspector-ctx-ring").is_some()
            && vcx.debug_bounds("inspector-ctx-remaining").is_some(),
        "检查器概览内应保留展示上下文环形图与剩余容量明细"
    );

    // 3) 点击顶栏设置按钮进入设置视图
    vcx.simulate_click(title_set.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.update(|_, cx| {
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Settings);
    });
}

#[gpui_kit::test]
async fn toasts_auto_dismiss_without_manual_close(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        ToastDispatch::info(cx, "提示词已更新");
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    assert!(
        vcx.debug_bounds("zhuye-toast-stack").is_some(),
        "派发轻提示后右下角 Toast 栈应可见"
    );
    vcx.read(|cx| {
        assert_eq!(store.read(cx).state().toasts().len(), 1);
    });

    vcx.executor().advance_clock(Duration::from_millis(3600));
    settle(&mut vcx);

    vcx.read(|cx| {
        assert!(
            store.read(cx).state().toasts().is_empty(),
            "超过自动关闭延时后右下角轻提示应自动清理"
        );
    });
    assert!(
        vcx.debug_bounds("zhuye-toast-stack").is_none(),
        "自动关闭后右下角 Toast 浮层不应继续遮挡界面"
    );
}

#[gpui_kit::test]
async fn boot_ui_harness_isolates_data_dir_from_real_zhuye_home(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let data_dir = zhuye_config::paths::data_dir().expect("isolated ZHUYE_HOME");
    let zhuye_env = std::env::var_os("ZHUYE_HOME").expect("ZHUYE_HOME must be set in tests");
    assert_eq!(data_dir, std::path::PathBuf::from(zhuye_env));
    if let Some(real_home) = std::env::var_os("HOME") {
        let real_zhuye = std::path::PathBuf::from(real_home).join(".zhuye");
        assert_ne!(
            data_dir, real_zhuye,
            "无头测试绝不得将数据目录指向真实用户 ~/.zhuye"
        );
    }
}
