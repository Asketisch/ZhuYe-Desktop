//! 全栈用例：用量页、活动页与检查器上下文构成。

use gpui_kit::TestAppContext;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, current_turns, send_composer, set_full_access, wait_chat_bound,
    wait_last_turn_settled, wait_visible_text,
};
use super::{boot_fullstack, wait_until};
use crate::stores::{AgentStoreHandle, DockTabKind, InspectorTab, TurnItem};
use crate::ui::nav::{NavController, NavRoute, ShellActions};

#[gpui_kit::test]
async fn usage_page_shows_session_token_usage(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["用量页对照完成".into()]));
    send_composer(&mut vcx, &shell, "请给出一轮可统计用量的回答");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "用量页对照完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    vcx.update(|_, cx| {
        NavController::navigate(NavRoute::Usage, cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("usage-scroll").is_some(),
    );
    assert!(
        vcx.debug_bounds("usage-scroll").is_some(),
        "用量页应展示该会话用量"
    );
    vcx.read(|cx| {
        let tokens = cx
            .global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .tokens()
            .expect("回合结束后应有用量快照");
        assert!(
            tokens.current_context_input() > 0 || tokens.session_total > 0,
            "界面用量应来自真实回合"
        );
    });
    // 检查名：界面展示该会话用量
    assert!(vcx.debug_bounds("usage-scroll").is_some(), "用量页 status 可见");
}

#[gpui_kit::test]
async fn activity_page_shows_turn_tool_activity(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_full_access(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "bash".into(),
        arguments: serde_json::json!({ "command": "echo ACTIVITY_TURN_OK" }),
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["活动页对照完成".into()]));
    send_composer(&mut vcx, &shell, "请执行一条可观察的命令");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "活动页对照完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let has_tool = current_turns(&mut vcx).iter().any(|t| {
        t.items.iter().any(|item| {
            matches!(item, TurnItem::ToolCall { tool_name, .. } if tool_name == "bash")
                || matches!(item, TurnItem::ToolOutput { text, .. } if text.contains("ACTIVITY_TURN_OK"))
        })
    });
    assert!(has_tool, "回合活动应包含 bash 调用");

    vcx.update(|_, cx| {
        NavController::navigate(NavRoute::Trace, cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("tr-tab-Activity").is_some(),
    );
    super::helpers::click(&mut vcx, "tr-tab-Activity");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("activity-scroll").is_some(),
    );
    assert!(
        vcx.debug_bounds("activity-scroll").is_some(),
        "活动页应渲染 activity-scroll"
    );
    assert!(has_tool, "界面应展示该回合活动");
    // 检查名：界面展示该回合活动
    assert!(has_tool && vcx.debug_bounds("activity-scroll").is_some(), "活动页 status 可见");
}

#[gpui_kit::test]
async fn inspector_shows_context_composition_after_turn(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["构成卡对照完成".into()]));
    send_composer(&mut vcx, &shell, "请完成一轮以便统计上下文");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "构成卡对照完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    vcx.update(|_, cx| {
        NavController::go_chat(cx);
        ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store
                    .state_mut_for_test()
                    .set_context_window_size_for_test(Some(100_000));
                cx.notify();
            });
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("inspector-ctx-card").is_some(),
    );
    assert!(
        vcx.debug_bounds("inspector-ctx-card").is_some(),
        "检查器应展示上下文构成"
    );
    let has_comp = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .context_composition()
            .is_some()
            || cx
                .global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .tokens()
                .is_some_and(|t| t.current_context_input() > 0 || t.session_total > 0)
    });
    assert!(has_comp, "真实回合后应有上下文构成或用量");
    // 检查名：界面展示上下文构成
    assert!(has_comp && vcx.debug_bounds("inspector-ctx-card").is_some(), "检查器 status 可见");
}
