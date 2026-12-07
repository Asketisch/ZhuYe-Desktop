//! 消息流智能吸底滚动、多题问答向导（单选跳转/上下题/提交门控）与计划状态胶囊回归测试。

use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};
use zhuye_protocol::{ApprovalPolicy, Question, QuestionOption};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::policy::{write_approval_policy, write_permission_preference};
use crate::stores::types::{PendingQuestion, Turn, TurnItem, TurnRunStatus};
use crate::stores::{AgentStoreHandle, DockTabKind, PreferencesStore};
use crate::ui::nav::ShellActions;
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

fn setup(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::Entity<crate::ui::HarnessAppShell>,
    VisualTestContext,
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
    (shell, vcx)
}

fn sample_turn(idx: usize) -> Turn {
    let body = (0..6)
        .map(|l| format!("第 {idx} 轮消息第 {l} 段内容：这是用于撑高消息流容器的测试文本。"))
        .collect::<Vec<_>>()
        .join("\n\n");
    Turn {
        id: format!("turn-{idx}"),
        rollout_id: None,
        items: vec![
            TurnItem::UserText {
                text: format!("用户提问 #{idx}"),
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
async fn message_list_auto_scrolls_to_bottom_unless_user_scrolls_up(cx: &mut TestAppContext) {
    let (shell, mut vcx) = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-scroll".into()));
            st.set_turns_for_test((0..10).map(sample_turn).collect());
            cx.notify();
        });
    });
    settle(&mut vcx);

    let msgs = vcx.read(|cx| shell.read(cx).chat.read(cx).messages.clone());
    let (off0, max0) = vcx.read(|cx| {
        let m = msgs.read(cx);
        assert!(m.is_following_bottom(), "初始应处于自动吸底跟随状态");
        (
            m.scroll_handle().offset().y,
            m.scroll_handle().max_offset().y,
        )
    });
    assert!(
        max0 > px(100.0),
        "测试前提应使消息列表可滚动，实际 max={max0:?}"
    );
    assert!(
        off0 <= -max0 + px(1.0),
        "打开较长会话后消息流应默认滚动到底部: off={off0:?}, max={max0:?}"
    );

    // 1) 跟随状态下追加新回复，必须自动滚动到新底部
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test().push_turn_for_test(Turn {
                id: "turn-stream".into(),
                rollout_id: None,
                items: vec![TurnItem::AssistantText {
                    text: "新增流式输出内容".into(),
                    streaming: true,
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
        let m = msgs.read(cx);
        let (off, max) = (
            m.scroll_handle().offset().y,
            m.scroll_handle().max_offset().y,
        );
        assert!(max > max0);
        assert!(
            off <= -max + px(1.0),
            "跟随状态下收到新消息应自动滚动到最新底部: off={off:?}, max={max:?}"
        );
    });

    // 2) 用户主动向上滚动查看历史：立刻解除吸底，后续新消息不得强行拉回底部
    let list_bounds = vcx
        .debug_bounds("zhuye-message-list")
        .expect("应渲染 zhuye-message-list");
    vcx.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(220.0))),
        ..Default::default()
    });
    settle(&mut vcx);
    let scrolled_y = vcx.read(|cx| {
        let m = msgs.read(cx);
        assert!(!m.is_following_bottom(), "用户向上滑动后应停止自动吸底");
        let off = m.scroll_handle().offset().y;
        let max = m.scroll_handle().max_offset().y;
        assert!(
            off > -max + px(50.0),
            "向上滑动后视口应离开底部: off={off:?}, max={max:?}"
        );
        off
    });

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            if let Some(TurnItem::AssistantText { text, .. }) = s
                .state_mut_for_test()
                .turns_mut_for_test()
                .last_mut()
                .and_then(|t| t.items.last_mut())
            {
                text.push_str("\n\n用户上滑后到来的新增分段内容\n\n再加一行撑高内容");
            }
            cx.notify();
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        let m = msgs.read(cx);
        assert!(!m.is_following_bottom());
        assert!(
            (m.scroll_handle().offset().y - scrolled_y).abs() < px(1.0),
            "用户上滑期间收到新回复不得拽回底部: now={:?}, kept={scrolled_y:?}",
            m.scroll_handle().offset().y
        );
    });

    // 3) 用户主动滑回最底部后恢复自动跟随
    vcx.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-600.0))),
        ..Default::default()
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        let m = msgs.read(cx);
        let (off, max) = (
            m.scroll_handle().offset().y,
            m.scroll_handle().max_offset().y,
        );
        assert!(m.is_following_bottom(), "滑回底部后应恢复自动吸底");
        assert!(off <= -max + px(1.0));
    });
}

#[gpui_kit::test]
async fn question_takeover_auto_advances_has_prev_next_and_hides_submit_until_complete(
    cx: &mut TestAppContext,
) {
    let (_shell, mut vcx) = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    let pq = PendingQuestion {
        id: "q-multi-1".into(),
        questions: vec![
            Question {
                header: "框架".into(),
                question: "选择静态框架？".into(),
                options: vec![
                    QuestionOption {
                        label: "Hexo".into(),
                        description: "Node 静态博客".into(),
                        preview: None,
                    },
                    QuestionOption {
                        label: "Zola".into(),
                        description: "Rust 生成器".into(),
                        preview: None,
                    },
                ],
                multi_select: false,
            },
            Question {
                header: "特性".into(),
                question: "需要哪些功能？".into(),
                options: vec![
                    QuestionOption {
                        label: "中英双语".into(),
                        description: "".into(),
                        preview: None,
                    },
                    QuestionOption {
                        label: "深色模式".into(),
                        description: "".into(),
                        preview: None,
                    },
                ],
                multi_select: true,
            },
        ],
    };

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test().push_pending_question_for_test(pq);
            cx.notify();
        });
    });
    settle(&mut vcx);

    // 初始第 1 题：底部有跳过/上一题/下一题，因存在未答题所以不显示提交
    assert!(vcx.debug_bounds("q-opt-0-0").is_some());
    assert!(vcx.debug_bounds("q-prev").is_some());
    assert!(vcx.debug_bounds("q-next").is_some());
    assert!(
        vcx.debug_bounds("q-submit").is_none(),
        "仍有题目未选择时绝不应显示提交按钮"
    );

    // 单选题选完自动跳到第 2 题，但第 2 题仍未答所以依然不显示提交
    click(&mut vcx, "q-opt-0-0");
    assert!(
        vcx.debug_bounds("q-opt-1-0").is_some() && vcx.debug_bounds("q-opt-0-0").is_none(),
        "单选题选完后应自动跳转到第二题"
    );
    assert!(vcx.debug_bounds("q-submit").is_none());

    // 测试底部上一题 / 下一题导航
    click(&mut vcx, "q-prev");
    assert!(
        vcx.debug_bounds("q-opt-0-0").is_some(),
        "点击上一题应回到第一题"
    );
    click(&mut vcx, "q-next");
    assert!(
        vcx.debug_bounds("q-opt-1-0").is_some(),
        "点击下一题应回到第二题"
    );

    // 第二题选中选项后全题已答，显示提交；取消勾选后再次隐藏提交
    click(&mut vcx, "q-opt-1-0");
    assert!(
        vcx.debug_bounds("q-submit").is_some(),
        "全部题目都有选择后应显示提交按钮"
    );
    click(&mut vcx, "q-opt-1-0");
    assert!(
        vcx.debug_bounds("q-submit").is_none(),
        "取消唯一已选变成未选状态后提交按钮应立即隐藏"
    );
}

#[gpui_kit::test]
async fn plan_mode_moves_to_chat_top_right_capsule_and_never_replaces_permission_pill(
    cx: &mut TestAppContext,
) {
    let (shell, mut vcx) = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    // 1) 在“询问”权限档位下开启 Plan 模式：底部权限按钮必须保持显示“询问”，会话右上胶囊展示计划状态
    vcx.update(|_, cx| {
        let prefs = cx.global::<PreferencesStore>();
        write_approval_policy(prefs, None, ApprovalPolicy::Prompt);
        write_permission_preference(prefs, None, "plan");
        store.update(cx, |s, cx| {
            s.set_permission_mode("plan", false, cx);
        });
    });
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("chat-plan-capsule").is_some(),
        "Plan 模式下会话区右上角必须展示计划状态胶囊"
    );
    let perm_bounds = vcx
        .debug_bounds("pick-perm")
        .expect("底栏权限选择胶囊应存在");
    let capsule_bounds = vcx.debug_bounds("chat-plan-capsule").unwrap();
    let chat_bounds = vcx.debug_bounds("viewring-chat").unwrap();
    assert!(
        capsule_bounds.right() <= chat_bounds.left() + px(2.0),
        "计划胶囊应位于会话区顶部右侧动作条附近"
    );

    // 断言权限胶囊文案保持“询问”而非“计划”，计划入口只在右上胶囊
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.read(|cx| {
        let prefs = cx.global::<PreferencesStore>();
        let policy = crate::stores::policy::read_approval_policy(prefs, None);
        assert_eq!(policy, ApprovalPolicy::Prompt);
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(st.permission_mode(), "plan");
        assert_eq!(
            crate::ui::input::pickers::permission_pill_label(st.permission_mode(), policy, cx),
            crate::i18n::t("composer.controls.perm.ask", Locale::ZhCn)
        );
        assert_eq!(
            crate::ui::input::pickers::permission_pill_label("plan", ApprovalPolicy::Auto, cx),
            crate::i18n::t("composer.controls.perm.auto", Locale::ZhCn)
        );
        assert_eq!(
            crate::ui::input::pickers::permission_pill_label(
                "plan",
                ApprovalPolicy::FullAccess,
                cx
            ),
            crate::i18n::t("composer.controls.perm.full", Locale::ZhCn)
        );
        let _ = (perm_bounds, &composer);
    });

    // 2) 点击右上角计划胶囊打开右栏 Plan 面板并点击“退出计划模式”恢复到原“询问”权限
    click(&mut vcx, "chat-plan-capsule");
    assert!(
        vcx.debug_bounds("plan-dock-exit").is_some(),
        "点击计划胶囊打开计划面板后应支持退出计划模式"
    );
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::Plan, cx));
    click(&mut vcx, "plan-dock-exit");
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .permission_mode(),
            "prompt"
        );
    });
    assert!(
        vcx.debug_bounds("chat-plan-capsule").is_none(),
        "退出计划模式后会话右上角计划胶囊应隐藏"
    );
    let _ = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
}

#[gpui_kit::test]
async fn scroll_to_bottom_button_tracks_scroll_position_and_ignores_goal_continuation(
    cx: &mut TestAppContext,
) {
    let (shell, mut vcx) = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-goal-scroll".into()));
            st.set_turns_for_test((0..10).map(sample_turn).collect());
            cx.notify();
        });
    });
    settle(&mut vcx);

    let msgs = vcx.read(|cx| shell.read(cx).chat.read(cx).messages.clone());
    assert!(
        vcx.debug_bounds("chat-scroll-to-bottom").is_none(),
        "初始位于底部时不应显示回到底部按钮"
    );

    // 1) 上滑后按钮显现，且追加 goal-cont-* 续跑回合与流式输出时保持阅读位置不拉底
    let list_bounds = vcx
        .debug_bounds("zhuye-message-list")
        .expect("应渲染 zhuye-message-list");
    vcx.simulate_event(ScrollEvent {
        position: list_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(180.0))),
        ..Default::default()
    });
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("chat-scroll-to-bottom").is_some(),
        "用户向上滑动离开底部后，输入框上方应出现回到底部按钮"
    );
    let paused_y = vcx.read(|cx| msgs.read(cx).scroll_handle().offset().y);

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test().push_turn_for_test(Turn {
                id: "goal-cont-1".into(),
                rollout_id: None,
                items: vec![
                    TurnItem::SystemNote {
                        text: "Goal 校验未通过，自动进入下一轮继续执行".into(),
                    },
                    TurnItem::AssistantText {
                        text: "第 2 轮自主继续执行输出\n\n继续验证测试".into(),
                        streaming: true,
                    },
                ],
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
        let m = msgs.read(cx);
        assert!(!m.is_following_bottom());
        assert!(
            (m.scroll_handle().offset().y - paused_y).abs() < px(1.0),
            "Goal 续跑期间不得擅自拉回底部: now={:?}, kept={paused_y:?}",
            m.scroll_handle().offset().y
        );
    });
    assert!(
        vcx.debug_bounds("chat-scroll-to-bottom").is_some(),
        "停留在上部期间回到底部按钮应持续可见"
    );

    // 2) 点击回到底部按钮：一键跳到底部、隐藏按钮并恢复流式跟随
    click(&mut vcx, "chat-scroll-to-bottom");
    settle(&mut vcx);
    vcx.read(|cx| {
        let m = msgs.read(cx);
        let (off, max) = (
            m.scroll_handle().offset().y,
            m.scroll_handle().max_offset().y,
        );
        assert!(m.is_following_bottom(), "点击回到底部后应恢复跟随状态");
        assert!(
            off <= -max + px(1.0),
            "点击后应立即滚动到底部: off={off:?}, max={max:?}"
        );
    });
    assert!(
        vcx.debug_bounds("chat-scroll-to-bottom").is_none(),
        "回到最底部后按钮应自动隐藏"
    );
}
