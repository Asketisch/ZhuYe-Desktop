//! Rollout 重放（消息/附件/Todo/Token 用量与缓存快照重构）单元测试。

use zhuye_protocol::{MessageRole, RolloutRecord, ThreadId, ToolExecutionPhase, TurnId};

use super::{
    strip_injected_system_blocks, todos_from_rollout, tokens_from_rollout, turns_from_rollout,
};
use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::types::{ToolCallStatus, TurnItem, TurnRunStatus, UserAttachmentMeta};

#[test]
fn strip_injected_blocks_preserves_user_prose() {
    let raw = "<system-reminder>env info\nmultiline</system-reminder>\nHello ZhuYe";
    assert_eq!(strip_injected_system_blocks(raw), "Hello ZhuYe");
}

#[test]
fn replay_restores_attachments_and_messages() {
    let tid = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::User,
            content: serde_json::json!([
                { "type": "text", "text": "@src/lib.rs:L1-L20" },
                { "type": "text", "text": "[图片 #1：剪贴板粘贴]" },
                { "type": "image", "data": [1u8, 2, 3], "mime_type": "image/png" },
                { "type": "text", "text": "Look at this" }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Assistant,
            content: serde_json::json!("Done!"),
        },
    ];
    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].items.len(), 3);
    match &turns[0].items[0] {
        TurnItem::UserAttachments { attachments } => {
            assert_eq!(attachments.len(), 2);
            assert!(matches!(
                &attachments[1],
                UserAttachmentMeta::Image { source: Some(s), .. } if s.contains("图片 #1")
            ));
        }
        other => panic!("expected attachments, got {other:?}"),
    }
}

#[test]
fn todos_from_rollout_restores_latest_todowrite_list() {
    let tid = TurnId::new();
    let records = vec![RolloutRecord::Message {
        turn_id: tid,
        role: MessageRole::Assistant,
        content: serde_json::json!([
            { "type": "tool_use", "id": "call-t1", "name": "TodoWrite", "args": {} },
            {
                "type": "tool_result",
                "call_id": "call-t1",
                "output": {
                    "content": [],
                    "is_error": false,
                    "metadata": {
                        "todos": [
                            { "content": "step A", "status": "completed" },
                            { "content": "step B", "status": "in_progress", "activeForm": "working B" }
                        ]
                    },
                    "elapsed_ms": 2
                }
            }
        ]),
    }];
    let todos = todos_from_rollout(&records);
    assert_eq!(todos.len(), 2);
    assert_eq!(todos[0].content, "step A");
    assert_eq!(todos[1].active_form.as_deref(), Some("working B"));
}

#[test]
fn tokens_from_rollout_reconstructs_session_usage_and_cache() {
    let tid = TurnId::new();
    let records = vec![
        RolloutRecord::SessionMeta {
            session_id: zhuye_protocol::ThreadId::new(),
            model: "relay/minimax-code/MiniMax-M3.1-Flash".into(),
            started_at: chrono::Utc::now(),
            workspace: None,
            parent_session_id: None,
        },
        RolloutRecord::TokenCount {
            turn_id: tid,
            usage: zhuye_protocol::event_msg::TokenUsage {
                input_tokens: 1000,
                output_tokens: 200,
                cached_tokens: 0,
                cache_write_tokens: 0,
                total_tokens: 1200,
            },
            cost_usd: Some(0.01),
            model: None,
            provider: Some("relay".into()),
            at: chrono::Utc::now(),
        },
        RolloutRecord::TokenCount {
            turn_id: tid,
            usage: zhuye_protocol::event_msg::TokenUsage {
                input_tokens: 2000,
                output_tokens: 100,
                cached_tokens: 500,
                cache_write_tokens: 0,
                total_tokens: 2100,
            },
            cost_usd: Some(0.02),
            model: Some("relay/minimax-code/MiniMax-M3.1-Flash".into()),
            provider: Some("relay".into()),
            at: chrono::Utc::now(),
        },
    ];
    let state = tokens_from_rollout(&records).expect("should restore token state");
    assert_eq!(state.session_total, 3300);
    assert_eq!(state.turn.input, 2000);
    assert_eq!(state.turn.cached, 500);
    assert_eq!(state.last_call_input, 2000);
    assert_eq!(
        state.last_model.as_deref(),
        Some("relay/minimax-code/MiniMax-M3.1-Flash")
    );
    let bucket = &state.by_model["relay/minimax-code/MiniMax-M3.1-Flash"];
    assert_eq!(bucket.input, 3000);
    assert_eq!(bucket.cached, 500);
    assert_eq!(bucket.calls, 2);
}

#[test]
fn tokens_from_rollout_tracks_last_call_cache_and_repairs_unfolded_segments() {
    let tid = TurnId::new();
    let records = vec![RolloutRecord::TokenCount {
        turn_id: tid,
        usage: zhuye_protocol::event_msg::TokenUsage {
            input_tokens: 500,
            output_tokens: 100,
            cached_tokens: 8_000,
            cache_write_tokens: 500,
            total_tokens: 600,
        },
        cost_usd: None,
        model: Some("openai/MiniMax-M3.1-Flash".into()),
        provider: Some("openai".into()),
        at: chrono::Utc::now(),
    }];
    let state = tokens_from_rollout(&records).expect("should restore unfolded token state");
    assert_eq!(state.last_call_input, 9_000);
    assert_eq!(state.last_call_cached, Some(8_000));
    assert_eq!(state.last_call_cache_write, Some(500));
    assert_eq!(state.session_total, 9_100);
    assert_eq!(state.current_context_input(), 9_000);
    assert_eq!(state.current_cache_metrics(), (8_000, 9_000, true));
}

#[test]
fn replay_restores_ask_user_question_card_across_messages() {
    let tid = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Assistant,
            content: serde_json::json!([
                {
                    "type": "tool_use",
                    "id": "call-q-1",
                    "name": "ask_user_question",
                    "args": {
                        "questions": [
                            {
                                "header": "框架",
                                "question": "选择渲染方案?",
                                "options": [
                                    { "label": "GPUI", "description": "原生 GPU 渲染" },
                                    { "label": "Web", "description": "网页技术栈" }
                                ],
                                "multi_select": false
                            }
                        ]
                    }
                }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::User,
            content: serde_json::json!([
                {
                    "type": "tool_result",
                    "call_id": "call-q-1",
                    "output": {
                        "content": [{ "type": "text", "text": "{\"answers\":[{\"selected\":[0],\"custom\":\"保留暗黑主题\"}]}" }],
                        "is_error": false,
                        "metadata": {
                            "answer_json": {
                                "answers": [{ "selected": [0], "custom": "保留暗黑主题" }]
                            }
                        },
                        "elapsed_ms": 850
                    }
                }
            ]),
        },
    ];

    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 1);
    assert_eq!(
        turns[0].items.len(),
        1,
        "tool_result 不应再泄露原始 ToolOutput"
    );
    match &turns[0].items[0] {
        TurnItem::QuestionCard {
            call_id,
            questions,
            status,
            answers,
            elapsed_ms,
            ..
        } => {
            assert_eq!(call_id, "call-q-1");
            assert_eq!(questions.len(), 1);
            assert_eq!(*status, QuestionCardStatus::Answered);
            assert_eq!(*elapsed_ms, Some(850));
            let ans = answers.as_ref().expect("应还原结构化答案");
            assert_eq!(ans.answers[0].selected, vec![0]);
            assert_eq!(ans.answers[0].custom.as_deref(), Some("保留暗黑主题"));
        }
        other => panic!("期望 TurnItem::QuestionCard，实际: {other:?}"),
    }
}

#[test]
fn replay_marks_aborted_turn_unclosed_tools_and_unknown_phase_as_error() {
    let tid = TurnId::new();
    let sid = ThreadId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": "run child" }]),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Assistant,
            content: serde_json::json!([
                { "type": "tool_use", "id": "call-ok", "name": "Read", "args": { "path": "a.rs" } },
                { "type": "tool_use", "id": "call-hang", "name": "call_coder", "args": {} },
                { "type": "tool_use", "id": "call-missing", "name": "bash", "args": {} }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Tool,
            content: serde_json::json!([
                {
                    "type": "tool_result",
                    "call_id": "call-ok",
                    "output": { "content": [], "is_error": false, "metadata": {}, "elapsed_ms": 5 }
                }
            ]),
        },
        RolloutRecord::ToolExecution {
            session_id: sid,
            turn_id: tid,
            call_id: "call-hang".into(),
            tool_name: "call_coder".into(),
            phase: ToolExecutionPhase::Unknown,
            is_error: None,
            at: chrono::Utc::now(),
        },
        RolloutRecord::InputDisposition {
            turn_id: tid,
            disposition: "aborted".into(),
            reason: "user_interrupt".into(),
            at: chrono::Utc::now(),
        },
    ];

    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].status, TurnRunStatus::Aborted);

    let tool_status = |cid: &str| {
        turns[0]
            .items
            .iter()
            .find_map(|item| match item {
                TurnItem::ToolCall {
                    call_id, status, ..
                } if call_id == cid => Some(*status),
                _ => None,
            })
            .expect("tool call should exist")
    };
    assert_eq!(tool_status("call-ok"), ToolCallStatus::Done);
    assert_eq!(tool_status("call-hang"), ToolCallStatus::Error);
    assert_eq!(tool_status("call-missing"), ToolCallStatus::Error);
}

#[test]
fn replay_records_failed_input_disposition_and_error_tool_result() {
    let tid = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Assistant,
            content: serde_json::json!([
                { "type": "tool_use", "id": "call-fail", "name": "bash", "args": {} }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Tool,
            content: serde_json::json!([
                {
                    "type": "tool_result",
                    "call_id": "call-fail",
                    "output": {
                        "content": [{ "type": "text", "text": "boom" }],
                        "is_error": true,
                        "metadata": {},
                        "elapsed_ms": 12
                    }
                }
            ]),
        },
        RolloutRecord::InputDisposition {
            turn_id: tid,
            disposition: "failed".into(),
            reason: "error:GOAL_VERIFY_FAILED:model must be nonempty".into(),
            at: chrono::Utc::now(),
        },
    ];

    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].status, TurnRunStatus::Aborted);
    assert!(turns[0].items.iter().any(|item| matches!(
        item,
        TurnItem::ToolCall { call_id, status: ToolCallStatus::Error, .. } if call_id == "call-fail"
    )));
    assert!(turns[0].items.iter().any(|item| matches!(
        item,
        TurnItem::Error { code, message }
            if code == "GOAL_VERIFY_FAILED" && message == "model must be nonempty"
    )));
}

#[test]
fn replay_restores_incomplete_complete_status_from_promoted_disposition() {
    let tid_iter = TurnId::new();
    let tid_tok = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid_iter,
            role: MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": "go" }]),
        },
        RolloutRecord::InputDisposition {
            turn_id: tid_iter,
            disposition: "promoted".into(),
            reason: "max_iterations".into(),
            at: chrono::Utc::now(),
        },
        RolloutRecord::Message {
            turn_id: tid_tok,
            role: MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": "go2" }]),
        },
        RolloutRecord::InputDisposition {
            turn_id: tid_tok,
            disposition: "promoted".into(),
            reason: "token_budget_exceeded".into(),
            at: chrono::Utc::now(),
        },
    ];
    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 2);
    assert_eq!(
        turns[0].complete_status,
        Some(zhuye_protocol::TurnStatus::MaxIterations)
    );
    assert_eq!(
        turns[1].complete_status,
        Some(zhuye_protocol::TurnStatus::TokenBudgetExceeded)
    );
}

#[test]
fn replay_hides_goal_continuation_user_bubbles_for_wrapped_and_legacy_records() {
    let tid1 = TurnId::new();
    let tid2 = TurnId::new();
    let tid3 = TurnId::new();
    let records = vec![
        RolloutRecord::Message {
            turn_id: tid1,
            role: MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": "帮我重构 submodule" }]),
        },
        RolloutRecord::Message {
            turn_id: tid1,
            role: MessageRole::Assistant,
            content: serde_json::json!([{ "type": "text", "text": "首轮完成" }]),
        },
        // 历史未加标签的双文本块（如会话 a9d8f0d4 落盘结构）
        RolloutRecord::Message {
            turn_id: tid2,
            role: MessageRole::User,
            content: serde_json::json!([
                {
                    "type": "text",
                    "text": "继续推进并执行当前目标（上一轮校验尚未达成目标，请基于事实状态继续完成改动与验证）。"
                },
                {
                    "type": "text",
                    "text": "[goal continuation] Continue working toward the active goal.\n\n<objective>goal</objective>"
                }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid2,
            role: MessageRole::Assistant,
            content: serde_json::json!([{ "type": "text", "text": "第二轮自主继续" }]),
        },
        // 新格式：<system-reminder> 包裹的续跑上下文
        RolloutRecord::Message {
            turn_id: tid3,
            role: MessageRole::User,
            content: serde_json::json!([
                {
                    "type": "text",
                    "text": "<system-reminder>[goal continuation] Continue working toward the active goal.</system-reminder>"
                }
            ]),
        },
        RolloutRecord::Message {
            turn_id: tid3,
            role: MessageRole::Assistant,
            content: serde_json::json!([{ "type": "text", "text": "第三轮达成目标" }]),
        },
    ];

    let (turns, _) = turns_from_rollout(&records);
    assert_eq!(turns.len(), 3);
    assert!(turns[0].items.iter().any(|it| matches!(
        it,
        TurnItem::UserText { text } if text == "帮我重构 submodule"
    )));
    for (idx, turn) in turns.iter().enumerate().skip(1) {
        assert!(
            !turn
                .items
                .iter()
                .any(|it| matches!(it, TurnItem::UserText { .. })),
            "自动续跑回合 turn[{idx}] 不得还原出伪用户气泡: {:?}",
            turn.items
        );
        assert!(turn.items.iter().any(|it| matches!(
            it,
            TurnItem::SystemNote { text } if text.contains("Goal")
        )));
    }
}

#[test]
fn detect_truncated_history_flags_missing_meta_with_mid_turn_start() {
    use super::replay_reconcile::detect_truncated_history;

    let tid = TurnId::new();
    let sid = ThreadId::new();

    // 1. 含 SessionMeta 的完整会话不误报。
    let full = vec![
        RolloutRecord::SessionMeta {
            session_id: sid,
            model: "m".into(),
            started_at: chrono::Utc::now(),
            workspace: None,
            parent_session_id: None,
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::User,
            content: serde_json::json!("hello"),
        },
    ];
    let (full_turns, _) = turns_from_rollout(&full);
    assert!(!detect_truncated_history(&full, &full_turns));

    // 2. 分片头部重写的 SessionMeta + PromptSelectionChanged 之后紧跟 ToolExecution（真实 5c363fcc 形态）。
    let truncated = vec![
        RolloutRecord::SessionMeta {
            session_id: sid,
            model: "m".into(),
            started_at: chrono::Utc::now(),
            workspace: None,
            parent_session_id: None,
        },
        RolloutRecord::PromptSelectionChanged { selection: None },
        RolloutRecord::ToolExecution {
            session_id: sid,
            turn_id: tid,
            call_id: "c1".into(),
            tool_name: "read_file".into(),
            phase: ToolExecutionPhase::Started,
            is_error: None,
            at: chrono::Utc::now(),
        },
        RolloutRecord::Message {
            turn_id: tid,
            role: MessageRole::Assistant,
            content: serde_json::json!("mid turn output"),
        },
    ];
    let (truncated_turns, _) = turns_from_rollout(&truncated);
    assert!(detect_truncated_history(&truncated, &truncated_turns));

    // 3. 合成测试夹具（首条是完整 UserText，虽无 SessionMeta）不误报截断。
    let synthetic = vec![RolloutRecord::Message {
        turn_id: tid,
        role: MessageRole::User,
        content: serde_json::json!("normal user prompt"),
    }];
    let (syn_turns, _) = turns_from_rollout(&synthetic);
    assert!(!detect_truncated_history(&synthetic, &syn_turns));
}
