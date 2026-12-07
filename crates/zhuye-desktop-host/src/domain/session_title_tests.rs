//! `domain::session_title` 流式标题状态机、注入剥离与边界单元测试。

use serde_json::json;
use zhuye_protocol::{MessageRole, RolloutRecord, ThreadId, TurnId};

use super::session_title::{
    TitleScanState, clean_message_text_for_title, collapse_and_truncate,
    derive_rollout_message_title, extract_rollout_message_text, strip_injection,
};

#[test]
fn strips_system_reminder_before_truncation_so_user_prefix_is_preserved() {
    let long_tail = "x".repeat(80);
    let content = json!(format!(
        "<system-reminder>{long_tail}</system-reminder>修复滚动条异常"
    ));
    let title = derive_rollout_message_title(&content, false).expect("derived");
    assert_eq!(title, "修复滚动条异常");
}

#[test]
fn skips_user_message_containing_only_injection_and_keeps_assistant_thinking_stripped() {
    let sid = ThreadId::new();
    let t1 = TurnId::new();
    let t2 = TurnId::new();
    let mut state = TitleScanState::new();

    state.push(&RolloutRecord::SessionMeta {
        parent_session_id: None,
        session_id: sid,
        model: "m".into(),
        started_at: chrono::Utc::now(),
        workspace: None,
    });
    assert!(!state.is_ready_to_stop());

    // 仅含注入块的用户消息不得伪造标题，也不会提前终止扫描。
    state.push(&RolloutRecord::Message {
        turn_id: t1,
        role: MessageRole::User,
        content: json!("<system-reminder>only env context</system-reminder>"),
    });
    assert!(!state.is_ready_to_stop());

    // `<thinking>` 在前缀位置的助手回复不应整段丢弃，而应剥离推理段并保留正文标题。
    state.push(&RolloutRecord::Message {
        turn_id: t2,
        role: MessageRole::Assistant,
        content: json!("<thinking>\n先分析原因\n</thinking>\n\n最终结论：保留正文"),
    });
    assert!(!state.is_ready_to_stop());

    let meta = state.finish();
    assert!(meta.has_conversation);
    assert!(!meta.is_user_title);
    assert_eq!(meta.turn_count, 2);
    assert_eq!(meta.title.as_deref(), Some("最终结论：保留正文"));
}

#[test]
fn streaming_scan_signals_early_stop_on_first_valid_user_message() {
    let mut state = TitleScanState::new();
    let t1 = TurnId::new();
    let t2 = TurnId::new();
    state.push(&RolloutRecord::Message {
        turn_id: t1,
        role: MessageRole::User,
        content: json!([{"type": "text", "text": "实现流式标题状态机"}]),
    });
    assert!(state.is_ready_to_stop());

    // 后续再推入助手或第二条用户消息不得覆盖首个用户标题。
    state.push(&RolloutRecord::Message {
        turn_id: t2,
        role: MessageRole::User,
        content: json!("第二条消息"),
    });
    let meta = state.finish();
    assert!(meta.is_user_title);
    assert_eq!(meta.title.as_deref(), Some("实现流式标题状态机"));
}

#[test]
fn collapse_and_truncate_and_strip_injection_preserve_edge_semantics() {
    assert_eq!(collapse_and_truncate("   \n\t ", 10), None);
    assert_eq!(
        collapse_and_truncate("hello   world\nline", 20).as_deref(),
        Some("hello world line")
    );
    assert_eq!(collapse_and_truncate("abcdef", 4).as_deref(), Some("abcd…"));
    assert_eq!(
        strip_injection("<system-reminder>x</system-reminder>"),
        "<system-reminder>x</system-reminder>"
    );
}

#[test]
fn filters_legacy_and_wrapped_goal_continuation_from_titles() {
    let direct_wake =
        "继续推进并执行当前目标（上一轮校验尚未达成目标，请基于事实状态继续完成改动与验证）。";
    let cont_block = "[goal continuation] Continue working toward the active goal.\n\n<objective>build</objective>";
    assert_eq!(clean_message_text_for_title(direct_wake, false), None);
    assert_eq!(clean_message_text_for_title(cont_block, false), None);
    assert_eq!(
        clean_message_text_for_title("继续推进当前目标(队列 goal 续跑)。", false),
        None
    );

    let combined = json!([
        {"type": "text", "text": direct_wake},
        {"type": "text", "text": cont_block}
    ]);
    assert_eq!(extract_rollout_message_text(&combined), None);

    let mixed_user = json!([
        {"type": "text", "text": "帮我看下构建日志"},
        {"type": "text", "text": cont_block}
    ]);
    assert_eq!(
        extract_rollout_message_text(&mixed_user).as_deref(),
        Some("帮我看下构建日志")
    );
}
