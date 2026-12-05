//! 悬浮工作区胶囊面板的多分节折叠、全部折叠与点按按钮/Esc 收起隐藏 UI 回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::event_msg::{SubagentRunStateMirror, SubagentStatusSnapshot};

use crate::i18n::{I18nState, Locale};
use crate::stores::types::{
    TodoItemState, TodoItemStatus, ToolCallStatus, Turn, TurnItem, TurnRunStatus,
};
use crate::stores::{AgentStoreHandle, PreferencesStore, ShellUiHandle};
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
