//! Rollout JSONL 重放时的工具状态与回合终止处置对账辅助函数。

use std::collections::HashMap;

use zhuye_protocol::{RolloutRecord, ToolExecutionPhase};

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
        t.items
            .iter()
            .any(|i| matches!(i, TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }))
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
