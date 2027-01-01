//! 全栈用例：落盘回放对照，以及子代理进度隔离。

use gpui_kit::TestAppContext;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, current_turns, require_session_tid, send_composer, set_full_access,
    visible_turn_text, wait_chat_bound, wait_last_turn_settled, wait_visible_text,
};
use super::replay_compare::{
    assert_live_matches_replay, normalize_live_turns, normalize_replayed_records,
};
use super::{boot_fullstack, wait_until};
use crate::stores::AgentStoreHandle;

#[gpui_kit::test]
async fn disk_replay_matches_live_visible_content(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::TextDeltas(vec![
        "回放对照".into(),
        "可见正文".into(),
    ]));

    send_composer(&mut vcx, &shell, "请给出可回放的回答");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "回放对照可见正文");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let live = normalize_live_turns(&current_turns(&mut vcx));
    let tid = require_session_tid(&mut vcx);
    let records = harness
        .host
        .block_on(zhuye_desktop_host::services::sessions::replay_session_records(tid))
        .expect("读取落盘记录");
    assert!(!records.is_empty(), "回合结束后磁盘上应有会话记录");
    let replayed = normalize_replayed_records(&records);
    assert_live_matches_replay(&live, &replayed);

    // 把回放结果灌回界面水合路径，确认消息列表仍能展示同一可见正文。
    let visible_live = visible_turn_text(&current_turns(&mut vcx));
    vcx.update(|_, cx| {
        let sid = cx
            .global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .loaded_session_id()
            .unwrap()
            .to_string();
        let agent = cx.global::<crate::app::HostRuntime>().agent.clone();
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store.hydrate_session_typed(sid, &records, &agent, cx);
            });
    });
    super::drive_fullstack_round(&mut vcx, &mut harness.events);
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "回放水合后消息列表应继续渲染"
    );
    let visible_replayed = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        visible_replayed.contains("回放对照可见正文"),
        "回放后界面可见内容应与实时一致 live={visible_live} replay={visible_replayed}"
    );
}

#[gpui_kit::test]
async fn subagent_progress_stays_out_of_main_conversation_and_context(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_full_access(&mut vcx);

    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "call_explorer".into(),
        arguments: serde_json::json!({ "prompt": "只在子代理内部汇报" }),
    });
    harness.model.push_reply(FakeModelReply::TextDeltas(vec![
        "CHILD_PROGRESS_MARK_不得进入主对话".into(),
    ]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["主代理收口完成".into()]));

    send_composer(&mut vcx, &shell, "请派一个探索子代理");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "主代理收口完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let turns = current_turns(&mut vcx);
    let assistant_and_thinking: String = turns
        .iter()
        .flat_map(|t| t.items.iter())
        .filter_map(|item| match item {
            crate::stores::TurnItem::AssistantText { text, .. }
            | crate::stores::TurnItem::Thinking { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !assistant_and_thinking.contains("CHILD_PROGRESS_MARK_不得进入主对话"),
        "子代理进度不得写进主对话正文: {assistant_and_thinking}"
    );
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "主对话消息列表应仍在"
    );

    vcx.read(|cx| {
        let state = cx.global::<AgentStoreHandle>().0.read(cx).state();
        let feed_hit = state
            .subagents()
            .feed
            .iter()
            .any(|e| e.text.contains("CHILD_PROGRESS_MARK_不得进入主对话"));
        assert!(
            feed_hit
                || state
                    .subagents()
                    .last_status
                    .as_ref()
                    .is_some_and(|s| !s.is_empty()),
            "子代理进度应留在子代理通道，feed={:?}",
            state.subagents().feed
        );
        let tokens = state.tokens().expect("回合结束后上下文统计应可被界面消费");
        // 假模型每次固定 prompt_tokens=8；若子代理用量并进主会话，最近一次输入会明显放大。
        let ctx = tokens.current_context_input();
        assert_eq!(
            ctx, 8,
            "上下文统计应仍是主会话最近一次调用量，实际 current_context_input={ctx}"
        );
    });
    // 检查名：子代理进度不进入主对话和上下文统计
    assert!(
        !assistant_and_thinking.contains("CHILD_PROGRESS_MARK_不得进入主对话"),
        "子代理进度不得写进主对话正文"
    );
    // 假模型不会上报窗口大小；写入已知窗口后，输入栏上下文环才能渲染并反映主会话用量。
    vcx.update(|_, cx| {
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
        |vcx| vcx.debug_bounds("comp-ctx-ring-active").is_some(),
    );
    assert!(
        vcx.debug_bounds("comp-ctx-ring-active").is_some(),
        "主会话收口后输入栏应显示活跃上下文环"
    );
}
