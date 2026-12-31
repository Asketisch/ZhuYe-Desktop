//! Rollout JSONL 重放时的工具状态与回合终止处置对账辅助函数。

use std::collections::HashMap;

use zhuye_protocol::{RolloutRecord, ToolExecutionPhase, TurnStatus};

use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::turns_question::close_pending_question_cards;
use crate::stores::types::{ToolCallStatus, Turn, TurnItem, TurnRunStatus};

/// 在重放的回合条目中更新匹配 `call_id` 的工具调用终态。
pub(crate) fn set_replayed_tool_status(
    items: &mut [TurnItem],
    call_id: &str,
    next_status: ToolCallStatus,
) {
    if call_id.is_empty() {
        return;
    }
    if let Some(TurnItem::ToolCall { status, .. }) = items
        .iter_mut()
        .rev()
        .find(|item| matches!(item, TurnItem::ToolCall { call_id: cid, .. } if cid == call_id))
    {
        *status = next_status;
    }
}

/// 尝试消费 `ToolExecution` / `InputDisposition` 对账记录；已处理返回 `true`。
pub(crate) fn apply_replayed_lifecycle_record(
    turns: &mut Vec<Turn>,
    index: &mut HashMap<String, usize>,
    record: &RolloutRecord,
) -> bool {
    match record {
        RolloutRecord::ToolExecution {
            turn_id,
            call_id,
            phase,
            is_error,
            ..
        } => {
            if let Some(&slot) = index.get(&turn_id.to_string()) {
                apply_replayed_tool_execution(&mut turns[slot].items, call_id, *phase, *is_error);
            }
            true
        }
        RolloutRecord::InputDisposition {
            turn_id,
            disposition,
            reason,
            ..
        } => {
            apply_replayed_input_disposition(
                turns,
                index,
                &turn_id.to_string(),
                disposition,
                reason,
            );
            true
        }
        _ => false,
    }
}

fn apply_replayed_tool_execution(
    items: &mut [TurnItem],
    call_id: &str,
    phase: ToolExecutionPhase,
    is_error: Option<bool>,
) {
    if call_id.is_empty() {
        return;
    }
    let Some(TurnItem::ToolCall { status, .. }) = items
        .iter_mut()
        .rev()
        .find(|item| matches!(item, TurnItem::ToolCall { call_id: cid, .. } if cid == call_id))
    else {
        return;
    };
    *status = match phase {
        ToolExecutionPhase::Started => ToolCallStatus::Running,
        ToolExecutionPhase::Completed => {
            if is_error == Some(true) || (is_error.is_none() && *status == ToolCallStatus::Error) {
                ToolCallStatus::Error
            } else {
                ToolCallStatus::Done
            }
        }
        ToolExecutionPhase::Unknown => ToolCallStatus::Error,
    };
}

fn apply_replayed_input_disposition(
    turns: &mut Vec<Turn>,
    index: &mut HashMap<String, usize>,
    turn_id: &str,
    disposition: &str,
    reason: &str,
) {
    match disposition {
        "promoted" => {
            let status = match reason {
                "max_iterations" => Some(TurnStatus::MaxIterations),
                "token_budget_exceeded" => Some(TurnStatus::TokenBudgetExceeded),
                _ => None,
            };
            if let (Some(st), Some(&slot)) = (status, index.get(turn_id)) {
                turns[slot].complete_status = Some(st);
            }
        }
        "aborted" | "discarded" => {
            if let Some(&slot) = index.get(turn_id) {
                turns[slot].status = TurnRunStatus::Aborted;
            }
        }
        "failed" => {
            let err_item = build_disposition_error_item(reason);
            if let Some(&slot) = index.get(turn_id) {
                turns[slot].status = TurnRunStatus::Aborted;
                if let Some(item) = err_item
                    && !turns[slot]
                        .items
                        .iter()
                        .any(|it| matches!(it, TurnItem::Error { .. }))
                {
                    turns[slot].items.push(item);
                }
            } else if let Some(item) = err_item {
                let slot = turns.len();
                turns.push(Turn {
                    id: turn_id.to_string(),
                    rollout_id: Some(turn_id.to_string()),
                    items: vec![item],
                    status: TurnRunStatus::Aborted,
                    tokens: None,
                    duration_ms: None,
                    completed_at: None,
                    complete_status: None,
                });
                index.insert(turn_id.to_string(), slot);
            }
        }
        _ => {}
    }
}

fn build_disposition_error_item(reason: &str) -> Option<TurnItem> {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (code, message) = if let Some(rest) = trimmed.strip_prefix("error:") {
        match rest.split_once(':') {
            Some((c, m)) => (c.trim().to_string(), m.trim().to_string()),
            None => (rest.trim().to_string(), trimmed.to_string()),
        }
    } else {
        ("turn_failed".to_string(), trimmed.to_string())
    };
    Some(TurnItem::Error {
        code: if code.is_empty() {
            "turn_failed".to_string()
        } else {
            code
        },
        message: if message.is_empty() {
            trimmed.to_string()
        } else {
            message
        },
    })
}

/// 在 rollout 重放收尾阶段关闭未决交互卡和未收到结果的工具调用。
pub(crate) fn finalize_replayed_turn(turn: &mut Turn) {
    close_pending_question_cards(&mut turn.items, QuestionCardStatus::Cancelled);
    for item in &mut turn.items {
        if let TurnItem::ToolCall { status, .. } = item
            && *status == ToolCallStatus::Running
        {
            *status = ToolCallStatus::Error;
        }
    }
}

/// 收尾整条重放回合列表：
/// - 宿主机确认会话仍运行中（`live_running == true`）时，保持尚未收到终态处置的最后一轮为 `Streaming`；
/// - 非运行态下，若回合缺少终态 `InputDisposition` 且仍存在未收尾工具调用（`Running`）或仅有用户输入无回复，
///   将其收敛为 `TurnRunStatus::Aborted` 并保留可读提示（兼容不含 `InputDisposition` 的正常历史旧会话）。
pub(crate) fn finalize_replayed_turns(
    turns: &mut [Turn],
    disposed_turns: &std::collections::HashSet<String>,
    live_running: bool,
) {
    let len = turns.len();
    for (idx, turn) in turns.iter_mut().enumerate() {
        let has_disposition = disposed_turns.contains(&turn.id);
        let is_live_tail = live_running
            && idx + 1 == len
            && !has_disposition
            && turn.status == TurnRunStatus::Done;
        if is_live_tail {
            turn.status = TurnRunStatus::Streaming;
            continue;
        }
        let had_running_tool = turn.items.iter().any(|item| {
            matches!(
                item,
                TurnItem::ToolCall {
                    status: ToolCallStatus::Running,
                    ..
                }
            )
        });
        let only_user_input = !turn.items.is_empty()
            && turn.items.iter().all(|item| {
                matches!(
                    item,
                    TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }
                )
            });
        finalize_replayed_turn(turn);
        if !has_disposition
            && turn.status == TurnRunStatus::Done
            && (had_running_tool || only_user_input)
        {
            turn.status = TurnRunStatus::Aborted;
            if !turn
                .items
                .iter()
                .any(|it| matches!(it, TurnItem::Error { .. }))
            {
                let message = if had_running_tool {
                    "该回合在工具执行未收尾时中断，未记录最终完成状态".to_string()
                } else {
                    "该回合在收到助手回复前中断，未记录最终完成状态".to_string()
                };
                turn.items.push(TurnItem::Error {
                    code: "incomplete_turn".to_string(),
                    message,
                });
            }
        }
    }
}

/// 识别早期分片因旧版 3 分片上限被滚动淘汰的截断会话：
/// 注：`zhuye-rollout::writer::rotate()` 会在保留的每个分片头部重写 `SessionMeta` /
/// `PromptSelectionChanged` 供索引识别，因此不能以 `SessionMeta` 存在与否判断完整度，
/// 而必须跳过头部元数据记录，检查首条实际回合记录/首轮是否从完整用户输入起步。
pub(crate) fn detect_truncated_history(records: &[RolloutRecord], turns: &[Turn]) -> bool {
    if records.is_empty() || turns.is_empty() {
        return false;
    }
    let first_turn_record = records.iter().find(|r| {
        matches!(
            r,
            RolloutRecord::Message { .. }
                | RolloutRecord::ToolExecution { .. }
                | RolloutRecord::InputDisposition { .. }
                | RolloutRecord::Compaction { .. }
        )
    });
    let first_turn_has_user = turns.first().is_some_and(|t| {
        t.items.iter().any(|i| {
            matches!(
                i,
                TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }
            )
        })
    });
    let starts_before_user = matches!(
        first_turn_record,
        Some(r) if !matches!(
            r,
            RolloutRecord::Message {
                role: zhuye_protocol::MessageRole::User,
                ..
            }
        )
    );
    !first_turn_has_user || starts_before_user
}

#[cfg(test)]
mod tests {
    use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord, ToolOutput, TurnId};

    use crate::stores::replay::turns_from_rollout_with_live;
    use crate::stores::types::{ToolCallStatus, TurnItem, TurnRunStatus};

    #[test]
    fn turns_from_rollout_with_live_keeps_post_tool_turn_streaming() {
        let tid = TurnId::new();
        let records = vec![
            RolloutRecord::Message {
                turn_id: tid,
                role: MessageRole::User,
                content: serde_json::json!([{ "type": "text", "text": "run test" }]),
            },
            RolloutRecord::Message {
                turn_id: tid,
                role: MessageRole::Assistant,
                content: serde_json::to_value(vec![ContentBlock::ToolUse {
                    id: "call-1".into(),
                    name: "bash".into(),
                    args: serde_json::json!({ "cmd": "echo ok" }),
                }])
                .unwrap(),
            },
            RolloutRecord::Message {
                turn_id: tid,
                role: MessageRole::Tool,
                content: serde_json::to_value(vec![ContentBlock::ToolResult {
                    call_id: "call-1".into(),
                    output: ToolOutput {
                        content: vec![ContentBlock::Text { text: "ok".into() }],
                        is_error: false,
                        metadata: serde_json::Value::Null,
                        elapsed_ms: 12,
                    },
                }])
                .unwrap(),
            },
        ];

        let (live_turns, _) = turns_from_rollout_with_live(&records, true);
        assert_eq!(live_turns.len(), 1);
        assert_eq!(live_turns[0].status, TurnRunStatus::Streaming);
        assert!(live_turns[0].items.iter().any(|it| matches!(
            it,
            TurnItem::ToolCall {
                status: ToolCallStatus::Done,
                ..
            }
        )));

        let (idle_turns, _) = turns_from_rollout_with_live(&records, false);
        assert_eq!(idle_turns[0].status, TurnRunStatus::Done);
    }

    #[test]
    fn missing_disposition_marks_truncated_turns_aborted_but_keeps_legacy_done() {
        let t_running = TurnId::new();
        let running_records = vec![
            RolloutRecord::Message {
                turn_id: t_running,
                role: MessageRole::User,
                content: serde_json::json!([{ "type": "text", "text": "run" }]),
            },
            RolloutRecord::Message {
                turn_id: t_running,
                role: MessageRole::Assistant,
                content: serde_json::to_value(vec![ContentBlock::ToolUse {
                    id: "c1".into(),
                    name: "bash".into(),
                    args: serde_json::json!({ "cmd": "sleep 99" }),
                }])
                .unwrap(),
            },
        ];
        let (turns, _) = turns_from_rollout_with_live(&running_records, false);
        assert_eq!(turns[0].status, TurnRunStatus::Aborted);
        assert!(turns[0].items.iter().any(|it| matches!(
            it,
            TurnItem::Error { code, .. } if code == "incomplete_turn"
        )));

        // 仅含 User 输入且无 InputDisposition 的截断回合标 Aborted。
        let t_user_only = TurnId::new();
        let user_only_records = vec![RolloutRecord::Message {
            turn_id: t_user_only,
            role: MessageRole::User,
            content: serde_json::json!([{ "type": "text", "text": "hello?" }]),
        }];
        let (turns, _) = turns_from_rollout_with_live(&user_only_records, false);
        assert_eq!(turns[0].status, TurnRunStatus::Aborted);

        // 兼容不含 InputDisposition 但已完整包含助手文本回复的历史旧会话。
        let t_legacy = TurnId::new();
        let legacy_records = vec![
            RolloutRecord::Message {
                turn_id: t_legacy,
                role: MessageRole::User,
                content: serde_json::json!([{ "type": "text", "text": "hi" }]),
            },
            RolloutRecord::Message {
                turn_id: t_legacy,
                role: MessageRole::Assistant,
                content: serde_json::json!([{ "type": "text", "text": "hello!" }]),
            },
        ];
        let (turns, _) = turns_from_rollout_with_live(&legacy_records, false);
        assert_eq!(turns[0].status, TurnRunStatus::Done);
    }
}
