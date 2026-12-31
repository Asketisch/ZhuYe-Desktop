//! 输入卡发送锁 `Cmd+Enter`、展开右侧栏防遮挡自适应底栏与问题超时自动隐藏回归测试。

use gpui_kit::{Focusable as _, Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::event_msg::{
    AskUserQuestionEvent, EventMsg, ToolCallBeginEvent, ToolCallEndEvent, TurnStartedEvent,
};
use zhuye_protocol::{ContentBlock, Event, Question, QuestionOption, ToolOutput, TurnId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{AgentStoreHandle, DockTabKind, PreferencesStore};
use crate::ui::input::composer::SendMode;
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn click_id(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("应存在 `{selector}`"));
    vcx.simulate_click(bounds.center(), Modifiers::default());
    settle(vcx);
}

fn start_running_turn_in_chat(
    vcx: &mut VisualTestContext,
    session_id: &str,
) -> gpui_kit::Entity<crate::stores::AgentStore> {
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        NavController::open_session(session_id, cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed(session_id.to_string(), &[], &agent, cx);
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-active",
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
    settle(vcx);
    store
}

#[gpui_kit::test]
async fn locked_send_blocks_plain_enter_but_submits_on_cmd_enter(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    let store = start_running_turn_in_chat(&mut vcx, "sess-cmd-enter");
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());

    // 空输入态下也可点击分体按钮右侧箭头，向上弹出模式切换菜单
    let split_before = vcx
        .debug_bounds("comp-send-split")
        .expect("应存在一体化分体发送按钮");
    click_id(&mut vcx, "comp-send-menu-btn");
    let popup_bounds = vcx
        .debug_bounds("comp-send-menu-popup")
        .expect("点击发送箭头后应在上方弹出模式菜单");
    assert!(
        popup_bounds.bottom() <= split_before.top() + px(4.0),
        "发送模式菜单 ({popup_bounds:?}) 应位于分体发送按钮 ({split_before:?}) 上方"
    );
    assert!(
        vcx.debug_bounds("comp-send-opt-enter").is_some()
            && vcx.debug_bounds("comp-send-opt-lock").is_some(),
        "弹出菜单应展示 Enter 发送与 锁定/Cmd(Ctrl)+Enter 两个选项"
    );

    // 选择「锁定发送 · Cmd/Ctrl+Enter 发送」
    click_id(&mut vcx, "comp-send-opt-lock");
    vcx.read(|cx| {
        assert!(
            !cx.global::<PreferencesStore>()
                .snapshot()
                .ui_prefs
                .send_on_enter,
            "点击锁定选项后 send_on_enter 应变为 false"
        );
    });
    assert!(
        vcx.debug_bounds("comp-send-menu-popup").is_none(),
        "选择模式后菜单应自动收起"
    );

    // 聚焦输入框并输入第一行后按普通 Enter：应换行而不发送
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |ta, cx| {
                ta.focus_handle(cx).focus(window, cx);
            });
        });
    });
    vcx.simulate_input("line 1");
    vcx.simulate_keystrokes("enter");
    settle(&mut vcx);

    vcx.read(|cx| {
        let ta_val = composer.read(cx).textarea.read(cx).value().to_string();
        assert_eq!(ta_val, "line 1\n", "锁定发送时普通 Enter 应仅插入换行");
        assert!(
            store.read(cx).state().queued_messages().is_empty(),
            "锁定发送时普通 Enter 不得提交消息"
        );
    });

    // 继续输入第二行并用 Cmd+Enter（非 macOS 为 Ctrl+Enter）提交
    vcx.simulate_input("line 2");
    let shortcut = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    vcx.simulate_keystrokes(shortcut);
    settle(&mut vcx);

    vcx.read(|cx| {
        let ta_val = composer.read(cx).textarea.read(cx).value().to_string();
        assert!(ta_val.is_empty(), "Cmd/Ctrl+Enter 提交后应清空输入框");
        let queued = store.read(cx).state().queued_messages();
        assert_eq!(queued.len(), 1, "Cmd/Ctrl+Enter 必须在锁定状态下完成提交");
        assert_eq!(queued[0].preview, "line 1\nline 2");
    });

    // 再次点开箭头切回「Enter 发送消息」后普通 Enter 应直接发送
    click_id(&mut vcx, "comp-send-menu-btn");
    click_id(&mut vcx, "comp-send-opt-enter");
    vcx.read(|cx| {
        assert!(
            cx.global::<PreferencesStore>()
                .snapshot()
                .ui_prefs
                .send_on_enter,
            "切回 Enter 发送后 send_on_enter 应恢复为 true"
        );
    });
    vcx.simulate_input("quick send");
    vcx.simulate_keystrokes("enter");
    settle(&mut vcx);

    vcx.read(|cx| {
        let queued = store.read(cx).state().queued_messages();
        assert_eq!(queued.len(), 2, "解锁后普通 Enter 应直接提交");
        assert_eq!(queued[1].preview, "quick send");
    });

    // 点击左半「发送」按钮提交时不得误触右侧模式菜单
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |ta, cx| {
                ta.focus_handle(cx).focus(window, cx);
            });
        });
    });
    vcx.simulate_input("via split click");
    settle(&mut vcx);
    click_id(&mut vcx, "comp-send-btn");
    assert!(
        vcx.debug_bounds("comp-send-menu-popup").is_none(),
        "点击分体发送按钮左半区域不得弹出模式菜单"
    );
    vcx.read(|cx| {
        let queued = store.read(cx).state().queued_messages();
        assert_eq!(queued.len(), 3, "点击分体发送左半区域应提交消息");
        assert_eq!(queued[2].preview, "via split click");
    });
}

#[gpui_kit::test]
async fn opening_right_dock_keeps_send_button_inside_composer_card(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1160.0), px(780.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    let _store = start_running_turn_in_chat(&mut vcx, "sess-dock-width");
    let pickers = vcx.read(|cx| {
        shell
            .read(cx)
            .chat
            .read(cx)
            .composer
            .read(cx)
            .pickers
            .clone()
    });

    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| {
            p.current_model_spec = "spark-2/qwen3.8-27b-nvfp4-extremely-long-spec".into();
            cx.notify();
        });
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        ShellActions::update_with_prefs(cx, |s, _, _| {
            s.dock_open = true;
            s.dock_width = 620;
        });
    });
    settle(&mut vcx);

    let chat = vcx
        .debug_bounds("chat-view-root")
        .expect("ChatView 根容器应存在");
    let card = vcx
        .debug_bounds("comp-card-root")
        .expect("Composer 输入卡应存在");
    let split = vcx
        .debug_bounds("comp-send-split")
        .expect("分体发送按钮容器应存在");
    let send = vcx.debug_bounds("comp-send-btn").expect("发送按钮应存在");
    let arrow = vcx
        .debug_bounds("comp-send-menu-btn")
        .expect("发送菜单箭头按钮应存在");

    for (name, b) in [
        ("分体容器", split),
        ("发送主体", send),
        ("箭头触发器", arrow),
    ] {
        assert!(
            b.size.width > px(10.0) && b.size.height > px(10.0),
            "{name} 尺寸必须有效: {b:?}"
        );
        assert!(
            b.left() >= card.left() - px(1.0) && b.right() <= card.right() + px(1.0),
            "展开右侧栏后 {name} ({b:?}) 不得超出输入卡右边界 ({card:?})"
        );
        assert!(
            b.right() <= chat.right() + px(1.0) && b.bottom() <= card.bottom() + px(1.0),
            "{name} ({b:?}) 应完整落在聊天区 ({chat:?}) 与输入卡 ({card:?}) 可视范围内"
        );
    }
}

#[gpui_kit::test]
async fn ask_user_question_timeout_hides_takeover_card_and_restores_composer(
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
    let store = start_running_turn_in_chat(&mut vcx, "sess-q-timeout-ui");
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "sub-q-1",
                        EventMsg::ToolCallBegin(ToolCallBeginEvent {
                            call_id: "call_q_ui".into(),
                            tool_name: "ask_user_question".into(),
                            args: serde_json::json!({}),
                            child_id: None,
                        }),
                    ),
                    Event::new(
                        "sub-q-2",
                        EventMsg::AskUserQuestion(AskUserQuestionEvent {
                            request_id: "req_q_ui".into(),
                            questions: vec![Question {
                                header: "模式".into(),
                                question: "选择执行方案".into(),
                                options: vec![
                                    QuestionOption {
                                        label: "方案 A".into(),
                                        description: "快速验证".into(),
                                        preview: None,
                                    },
                                    QuestionOption {
                                        label: "方案 B".into(),
                                        description: "完整检查".into(),
                                        preview: None,
                                    },
                                ],
                                multi_select: false,
                            }],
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

    assert!(
        vcx.debug_bounds("q-opt-0-0").is_some(),
        "ask_user_question 挂起期间应展示问题选项卡"
    );
    assert!(
        vcx.debug_bounds("comp-card-root").is_none(),
        "问题选项卡接管期间应暂时隐藏主输入卡"
    );

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-q-3",
                    EventMsg::ToolCallEnd(ToolCallEndEvent {
                        call_id: "call_q_ui".into(),
                        output: ToolOutput {
                            content: vec![ContentBlock::text(
                                "tool 'ask_user_question' timed out after 120001ms",
                            )],
                            is_error: true,
                            metadata: serde_json::json!({ "timeout_ms": 120000 }),
                            elapsed_ms: 120001,
                        },
                        is_error: true,
                        elapsed_ms: 120001,
                        child_id: None,
                        args: None,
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

    assert!(
        vcx.debug_bounds("q-opt-0-0").is_none(),
        "提问超时 ToolCallEnd 到达后必须立即隐藏选项卡"
    );
    assert!(
        vcx.debug_bounds("comp-card-root").is_some(),
        "选项卡隐藏后应恢复主输入卡渲染"
    );
}

#[gpui_kit::test]
async fn running_turn_with_inspector_open_stays_single_row_without_duplicate_queue_pill(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    let _store = start_running_turn_in_chat(&mut vcx, "sess-bar-layout");
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    let pickers = vcx.read(|cx| composer.read(cx).pickers.clone());

    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| {
            p.current_model_spec = "other/minimax-code/MiniMax-M3.1-Flash".into();
            cx.notify();
        });
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        ShellActions::update_with_prefs(cx, |s, _, _| {
            s.dock_open = true;
            s.dock_width = 440;
        });
    });
    settle(&mut vcx);

    // 不得在停止按钮旁重复渲染第二个“排队”胶囊
    assert!(
        vcx.debug_bounds("comp-mode-steer").is_none(),
        "运行态底栏不应在分体排队按钮旁重复显示 comp-mode-steer 胶囊"
    );

    let plus = vcx.debug_bounds("comp-plus").expect("应存在 + 按钮");
    let perm = vcx.debug_bounds("pick-perm").expect("应存在权限选择器");
    let ctx = vcx
        .debug_bounds("comp-context-remaining")
        .expect("应存在上下文环指示器");
    let model = vcx.debug_bounds("pick-model").expect("应存在模型选择器");
    let effort = vcx.debug_bounds("pick-effort").expect("应存在深度选择器");
    let stop = vcx.debug_bounds("comp-stop").expect("应存在停止按钮");
    let split = vcx
        .debug_bounds("comp-send-split")
        .expect("应存在分体发送按钮");

    for (name, b) in [
        ("plus", plus),
        ("perm", perm),
        ("ctx", ctx),
        ("model", model),
        ("effort", effort),
        ("stop", stop),
    ] {
        assert!(
            (b.center().y - split.center().y).abs() <= px(4.0),
            "1280px 开侧栏+检查器时底栏 {name} ({b:?}) 应与发送按钮 ({split:?}) 处于同一水平行"
        );
    }
    assert!(
        perm.right() <= ctx.left() + px(2.0)
            && ctx.right() <= model.left() + px(2.0)
            && model.right() <= effort.left() + px(2.0)
            && effort.right() <= stop.left() + px(2.0)
            && stop.right() <= split.left() + px(2.0),
        "底栏各控件必须从左到右有序排列无重叠: perm={perm:?} ctx={ctx:?} model={model:?} effort={effort:?} stop={stop:?} split={split:?}"
    );

    // 运行态点击分体发送箭头，可在弹出菜单中切换排队 / 转向模式
    click_id(&mut vcx, "comp-send-menu-btn");
    assert!(
        vcx.debug_bounds("comp-send-opt-queue").is_some()
            && vcx.debug_bounds("comp-send-opt-steer").is_some(),
        "运行态发送模式菜单应提供排队与转向选项"
    );
    click_id(&mut vcx, "comp-send-opt-steer");
    vcx.read(|cx| {
        assert_eq!(
            composer.read(cx).send_mode,
            SendMode::Steer,
            "点击转向选项应将 send_mode 切为 Steer"
        );
    });
}
