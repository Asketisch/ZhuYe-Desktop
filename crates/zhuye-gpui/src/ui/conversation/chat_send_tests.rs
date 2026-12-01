//! 工作区新建会话、首条消息自动建绑、安装期等待、失败显式报错与消息流/输入框布局回归测试。

use gpui_kit::component::input::Position;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::EventMsg;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, Turn, TurnItem, TurnRunStatus};
use crate::ui::nav::{NavHandle, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

fn drive_events(
    vcx: &mut VisualTestContext,
    rt: &tokio::runtime::Runtime,
    session_rx: &mut tokio::sync::broadcast::Receiver<zhuye_protocol::Event>,
    rounds: usize,
) -> Vec<EventMsg> {
    let mut received = Vec::new();
    for _ in 0..rounds {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(vcx);
        while let Ok(ev) = session_rx.try_recv() {
            received.push(ev.msg);
        }
        let nav_ready = vcx.read(|cx| {
            let nav = cx.global::<NavHandle>().0.read(cx);
            matches!(nav.route, NavRoute::Chat) && nav.active_session_id.is_some()
        });
        if nav_ready
            && received
                .iter()
                .any(|m| matches!(m, EventMsg::TurnStarted(_)))
        {
            break;
        }
    }
    received
}

fn setup_chat_window(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::Entity<crate::ui::HarnessAppShell>,
    VisualTestContext,
    std::sync::Arc<tokio::runtime::Runtime>,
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
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
    (shell, vcx, rt)
}

#[gpui_kit::test]
async fn workspace_new_chat_creates_session_triggers_agent_and_keeps_composer_visible(
    cx: &mut TestAppContext,
) {
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_ws = MinimalAgent::workspace_override();

    let (shell, mut vcx, rt) = setup_chat_window(cx);
    let ws_a = tempfile::tempdir().expect("ws_a");
    let ws_b = tempfile::tempdir().expect("ws_b");
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    agent.set_workspace(ws_a.path().to_path_buf());
    rt.block_on(async {
        *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
        agent.install_agent_thread().await;
    });
    let mut session_rx = agent.subscribe_session();

    // 模拟在侧栏工作区点击 `+` 新建会话切换到 ws_b
    let sidebar = vcx.read(|cx| shell.read(cx).sidebar.clone());
    let ws_b_str = ws_b.path().display().to_string();
    vcx.update(|_, cx| {
        sidebar.update(cx, |s, cx| s.new_chat_in_workspace(ws_b_str.clone(), cx));
    });
    for _ in 0..8 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
    }

    vcx.read(|cx| {
        assert!(zhuye_desktop_host::workspace_state::same_path(
            &agent.workspace(),
            ws_b.path()
        ));
        let nav = cx.global::<NavHandle>().0.read(cx);
        assert_eq!(nav.route, NavRoute::Home);
        assert!(nav.active_session_id.is_none());
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state
                .loaded_session_id
                .is_none()
        );
    });
    assert!(
        vcx.debug_bounds("comp-card-root").is_some(),
        "切到目标工作区首页后输入卡应正常展示"
    );

    // 输入消息并触发发送
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |st, cx| {
                st.set_value("hello from ws_b", window, cx);
            });
        });
    });
    settle(&mut vcx);
    let send_btn = vcx.debug_bounds("comp-send-btn").expect("应存在发送按钮");
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let received = drive_events(&mut vcx, &rt, &mut session_rx, 25);
    if let Some(prev) = prev_ws {
        agent.set_workspace(prev);
    }

    assert!(
        received
            .iter()
            .any(|m| matches!(m, EventMsg::TurnStarted(_))),
        "在工作区新建会话后发送消息应真实触发 Agent TurnStarted；实际={received:?}"
    );
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        let bound = agent
            .bound_session_id()
            .expect("应已自动创建并绑定 session");
        let nav = cx.global::<NavHandle>().0.read(cx);
        assert_eq!(nav.route, NavRoute::Chat);
        assert_eq!(
            nav.active_session_id.as_deref(),
            Some(bound.to_string().as_str())
        );
        assert_eq!(
            store.state.loaded_session_id.as_deref(),
            Some(bound.to_string().as_str())
        );
        assert_eq!(store.state.turns.len(), 1);
        let thread_ws = agent.thread_workspace().expect("绑定线程应记录工作区");
        assert!(
            zhuye_desktop_host::workspace_state::same_path(&thread_ws, ws_b.path()),
            "AgentThread 应绑定在新工作区 ws_b，实际={}",
            thread_ws.display()
        );
    });
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "发送后应切出首页并渲染消息列表"
    );
    let card_b = vcx
        .debug_bounds("comp-card-root")
        .expect("发送后输入卡必须仍留在视口内，不得消失");
    let input_b = vcx
        .debug_bounds("comp-input-wrap")
        .expect("发送后实际文本输入区域必须仍留在视口内");
    assert!(
        card_b.bottom() <= px(820.0) && input_b.size.height >= px(84.0),
        "输入卡应在 820px 窗口底部完全可见且高度不被挤压: card={card_b:?}, input={input_b:?}"
    );
}

#[gpui_kit::test]
async fn deferred_submit_while_install_in_flight_waits_binds_and_succeeds(cx: &mut TestAppContext) {
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_ws = MinimalAgent::workspace_override();

    let (shell, mut vcx, rt) = setup_chat_window(cx);
    let ws = tempfile::tempdir().expect("ws");
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    agent.set_workspace(ws.path().to_path_buf());
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.mark_install_started();
    let mut session_rx = agent.subscribe_session();

    // 在 install_agent_thread 尚未完成时立即提交首条消息
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |st, cx| {
                st.set_value("early message during boot", window, cx);
            });
            comp.submit(window, cx);
        });
    });
    settle(&mut vcx);

    let agent_bg = agent.clone();
    rt.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        agent_bg.install_agent_thread().await;
    });

    let received = drive_events(&mut vcx, &rt, &mut session_rx, 35);
    if let Some(prev) = prev_ws {
        agent.set_workspace(prev);
    }

    assert!(
        received
            .iter()
            .any(|m| matches!(m, EventMsg::TurnStarted(_))),
        "启动安装完成后应放行等待中的首条消息并触发 TurnStarted；实际={received:?}"
    );
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(store.state.last_error.is_none());
        assert!(agent.bound_session_id().is_some());
    });
}

#[gpui_kit::test]
async fn tall_message_list_never_pushes_composer_out_of_viewport(cx: &mut TestAppContext) {
    let (shell, mut vcx, _rt) = setup_chat_window(cx);
    let agent_store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    vcx.update(|_, cx| {
        agent_store.update(cx, |s, cx| {
            s.state.turns = (0..25)
                .map(|i| Turn {
                    id: format!("t-{i}"),
                    rollout_id: None,
                    status: TurnRunStatus::Done,
                    tokens: None,
                    duration_ms: None,
                    completed_at: None,
                    complete_status: None,
                    items: vec![
                        TurnItem::UserText {
                            text: format!("Question {i}"),
                        },
                        TurnItem::AssistantText {
                            text: format!("Long answer line {i}\nwith multiple\nlines of text"),
                            streaming: false,
                        },
                    ],
                })
                .collect();
            cx.notify();
        });
    });
    settle(&mut vcx);
    let _ = shell;

    let msg_b = vcx
        .debug_bounds("zhuye-message-list")
        .expect("消息区应存在");
    let card_b = vcx.debug_bounds("comp-card-root").expect("输入卡应存在");
    let input_b = vcx.debug_bounds("comp-input-wrap").expect("输入区应存在");
    let bar_b = vcx.debug_bounds("zhuye-statusbar").expect("底栏应存在");
    assert!(msg_b.size.height > px(0.0));
    assert!(
        card_b.bottom() <= bar_b.top() + px(1.0) && input_b.size.height >= px(84.0),
        "长消息列表下输入卡不得被挤出视口: card={card_b:?}, bar={bar_b:?}, input={input_b:?}"
    );
}

#[gpui_kit::test]
async fn submission_failure_surfaces_error_item_and_toast_instead_of_silent_hang(
    cx: &mut TestAppContext,
) {
    let (shell, mut vcx, rt) = setup_chat_window(cx);
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    *agent.inner.degraded_reason.lock() = Some("missing api key".to_string());
    agent.mark_install_started();
    let _ = agent.inner.install_ready.send(true);

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |st, cx| {
                st.set_value("will fail loudly", window, cx);
            });
            comp.submit(window, cx);
        });
    });
    for _ in 0..8 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
    }

    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(store.state.loaded_session_id.is_none());
        assert_eq!(store.state.turns.len(), 1);
        assert_eq!(store.state.turns[0].status, TurnRunStatus::Aborted);
        assert!(store.state.turns[0]
            .items
            .iter()
            .any(|it| matches!(it, TurnItem::Error { message, .. } if message.contains("missing api key"))));
        assert_eq!(store.state.last_error.as_deref(), Some("missing api key"));
        assert!(store
            .state
            .toasts
            .iter()
            .any(|t| t.kind == ToastKind::Error && t.message.contains("missing api key")));
    });
    assert!(
        vcx.debug_bounds("comp-card-root").is_some(),
        "提交失败报错后输入卡仍应保留"
    );
}

#[gpui_kit::test]
async fn plan_and_goal_slash_commands_create_session_trigger_agent_and_keep_composer(
    cx: &mut TestAppContext,
) {
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_ws = MinimalAgent::workspace_override();

    let (shell, mut vcx, rt) = setup_chat_window(cx);
    let ws = tempfile::tempdir().expect("ws_plan");
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    agent.set_workspace(ws.path().to_path_buf());
    rt.block_on(async {
        let cfg = zhuye_config::load_from_str(
            "[[model_group]]\nid=\"minimax\"\nendpoint=\"anthropic\"\nmodel=\"MiniMax-M3.1-Flash\"\n[active]\ngroup=\"minimax\"",
        )
        .expect("minimax cfg");
        *agent.inner.cfg.write() = cfg;
        agent.install_agent_thread().await;
    });
    let mut session_rx = agent.subscribe_session();

    // 1) MiniMax + 点击 `+ -> 计划`：填充 `/plan ` 且光标在末尾，继续输入即发送 `/plan <任务>`，绝不能报 PROMPT_PROFILE_NOT_FOUND
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    click(&mut vcx, "comp-plus");
    click(&mut vcx, "plus-act-plan");
    vcx.read(|cx| {
        let ta = composer.read(cx).textarea.read(cx);
        assert_eq!(ta.value(), "/plan ");
        assert_eq!(ta.cursor_position(), Position::new(0, 6));
    });
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea
                .update(cx, |st, cx| st.insert("构建官网介绍项目", window, cx));
        });
    });
    settle(&mut vcx);
    let send_btn = vcx.debug_bounds("comp-send-btn").expect("应存在发送按钮");
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let plan_events = drive_events(&mut vcx, &rt, &mut session_rx, 25);
    assert!(
        plan_events
            .iter()
            .any(|m| matches!(m, EventMsg::TurnStarted(_))),
        "`/plan <任务>` 应创建会话并触发 Agent TurnStarted；实际={plan_events:?}"
    );
    assert!(
        !plan_events
            .iter()
            .any(|m| matches!(m, EventMsg::Error(e) if e.code == "PROMPT_PROFILE_NOT_FOUND")),
        "MiniMax + /plan 不得触发 PROMPT_PROFILE_NOT_FOUND；实际={plan_events:?}"
    );
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(agent.bound_session_id().is_some());
        assert_eq!(store.state.turns.len(), 1);
        assert!(store.state.pending_plan.is_none());
        assert_eq!(store.state.permission_mode, "plan");
        assert!(
            !store
                .state
                .toasts
                .iter()
                .any(|t| t.kind == ToastKind::Error)
        );
        assert!(matches!(
            store.state.turns[0].items.first(),
            Some(TurnItem::UserText { text }) if text == "构建官网介绍项目"
        ));
    });
    assert!(
        vcx.debug_bounds("comp-card-root").is_some()
            && vcx.debug_bounds("comp-input-wrap").is_some(),
        "`/plan <任务>` 发送后输入框必须继续展示，不得消失"
    );

    // 2) 清回首页并发送 `/goal <目标>`：先建绑会话再挂载 goal 校验器并启动任务
    vcx.update(|_, cx| {
        let store = cx.global::<AgentStoreHandle>().0.clone();
        store.update(cx, |s, cx| s.clear_to_home(cx));
        crate::ui::nav::NavController::go_home(cx);
    });
    settle(&mut vcx);
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.prefill("/goal 补全官网单元测试".to_string(), None, window, cx);
            comp.submit(window, cx);
        });
    });
    let goal_events = drive_events(&mut vcx, &rt, &mut session_rx, 25);
    if let Some(prev) = prev_ws {
        agent.set_workspace(prev);
    }

    let has_goal_err = goal_events
        .iter()
        .any(|m| matches!(m, EventMsg::Error(e) if e.code == "GOAL_NO_CLIENT"));
    assert!(
        goal_events
            .iter()
            .any(|m| matches!(m, EventMsg::TurnStarted(_)))
    );
    assert!(
        has_goal_err || agent.goal_snapshot().is_some(),
        "actual={goal_events:?}"
    );
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(store.state.goal_active && agent.bound_session_id().is_some());
        assert_eq!(store.state.turns.len(), 1);
    });
}

#[gpui_kit::test]
async fn pending_plan_keeps_composer_visible_with_inline_plan_bar(cx: &mut TestAppContext) {
    let (_shell, mut vcx, _rt) = setup_chat_window(cx);
    let agent_store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    vcx.update(|_, cx| {
        agent_store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[zhuye_protocol::Event::new(
                    "p-ev",
                    EventMsg::PlanReady(zhuye_protocol::event_msg::PlanReadyEvent {
                        plan_id: zhuye_protocol::PlanId::new(),
                        markdown: "# 官网规划\n1. 初始化 Hexo".into(),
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

    let mut has = |id| vcx.debug_bounds(id).is_some();
    assert!(
        has("comp-card-root")
            && has("comp-input-wrap")
            && has("plan-bar-approve")
            && has("plan-bar-view"),
        "`pending_plan` 存在时输入框与内嵌计划审批条应同时可见"
    );
}
