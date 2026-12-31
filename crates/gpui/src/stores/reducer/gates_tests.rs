//! `stores::reducer::gates` 单元测试（自 `gates.rs` 拆出守 ≤ 500 行预算）。

use super::*;
use zhuye_protocol::{Event, EventMsg};

use crate::stores::reducer::reduce_event;

#[test]
fn tool_call_end_protected_git_error_emits_actionable_toast() {
    let mut state = AgentState::default();
    let bash_ev = Event::new(
        "t-git",
        EventMsg::ToolCallEnd(ToolCallEndEvent {
            call_id: "c-git".into(),
            output: ToolOutput {
                content: vec![ContentBlock::text(
                    "fatal: Unable to create '.git/index.lock': Operation not permitted",
                )],
                is_error: true,
                metadata: serde_json::json!({
                    "exit_code": 128,
                    "path_protection": {
                        "enforced": ["/repo/.git", "/repo/.agents"],
                        "unsupported": []
                    }
                }),
                elapsed_ms: 12,
            },
            is_error: true,
            elapsed_ms: 12,
            child_id: None,
            args: None,
            tool_name: None,
        }),
    );
    let effects = reduce_event(&mut state, &bash_ev);
    assert!(
        effects
            .toasts
            .iter()
            .any(|t| { t.kind == ToastKind::Warn && t.i18n_key == Some("sandbox.gitBlockedHint") }),
        "受保护 .git 写失败必须发出 sandbox.gitBlockedHint Toast: {:?}",
        effects.toasts
    );

    let fs_ev = Event::new(
        "t-git-fs",
        EventMsg::ToolCallEnd(ToolCallEndEvent {
            call_id: "c-git-fs".into(),
            output: ToolOutput {
                content: vec![ContentBlock::text(
                    "permission denied: 拒绝写入工作区元数据目录 .git(.git/.zhuye/.agents/.aws 保持只读)",
                )],
                is_error: true,
                metadata: serde_json::json!({}),
                elapsed_ms: 3,
            },
            is_error: true,
            elapsed_ms: 3,
            child_id: None,
            args: None,
            tool_name: None,
        }),
    );
    let fs_effects = reduce_event(&mut state, &fs_ev);
    assert!(
        fs_effects
            .toasts
            .iter()
            .any(|t| t.i18n_key == Some("sandbox.gitBlockedHint")),
        "文件工具拒绝 .git 写同样应发出提示: {:?}",
        fs_effects.toasts
    );
}

#[test]
fn clear_finished_question_gate_preserves_other_concurrent_questions() {
    let mut state = AgentState::default();
    state.current.pending_questions.push(PendingQuestion {
        id: "req-1".into(),
        questions: Vec::new(),
    });
    state.current.pending_questions.push(PendingQuestion {
        id: "req-2".into(),
        questions: Vec::new(),
    });
    let output = ToolOutput {
        content: vec![ContentBlock::text("tool 'ask_user_question' timed out")],
        is_error: true,
        metadata: serde_json::json!({}),
        elapsed_ms: 5,
    };
    clear_finished_question_gate(
        &mut state,
        Some("ask_user_question"),
        "call-1",
        Some("req-1"),
        true,
        &output,
    );
    let remaining: Vec<&str> = state
        .current
        .pending_questions
        .iter()
        .map(|q| q.id.as_str())
        .collect();
    assert_eq!(remaining, vec!["req-2"]);
}

#[test]
fn clear_finished_question_gate_ignores_unrelated_tool_timeout_text() {
    let mut state = AgentState::default();
    state.current.pending_ask_user.push(PendingAskUser {
        id: "ask-1".into(),
        prompt: "continue?".into(),
        placeholder: None,
        secret: false,
    });
    let output = ToolOutput {
        content: vec![ContentBlock::text("tool 'ask_user' timed out")],
        is_error: true,
        metadata: serde_json::json!({}),
        elapsed_ms: 5,
    };
    clear_finished_question_gate(&mut state, Some("bash"), "call-bash", None, true, &output);
    assert_eq!(state.current.pending_ask_user.len(), 1);
}

#[test]
fn clear_finished_question_gate_does_not_clear_sole_unrelated_question_with_mismatched_id() {
    let mut state = AgentState::default();
    state.current.pending_questions.push(PendingQuestion {
        id: "req-2".into(),
        questions: Vec::new(),
    });
    let output = ToolOutput {
        content: vec![ContentBlock::text("late end")],
        is_error: false,
        metadata: serde_json::json!({}),
        elapsed_ms: 5,
    };
    clear_finished_question_gate(
        &mut state,
        Some("ask_user_question"),
        "call-1",
        Some("req-1"),
        false,
        &output,
    );
    assert_eq!(state.current.pending_questions.len(), 1);
    assert_eq!(state.current.pending_questions[0].id, "req-2");
}
