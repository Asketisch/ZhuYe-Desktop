//! 问题选项卡（`ask_user_question`）在实时流与历史 Rollout 重放间的统一状态解析与合并。

use zhuye_protocol::{AskUserAnswer, ContentBlock, Question, ToolOutput};

use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::turns::append_item;
use crate::stores::types::{Turn, TurnItem};

/// 判断工具调用名是否为结构化问题选项卡工具。
pub fn is_ask_question_tool(name: &str) -> bool {
    name.eq_ignore_ascii_case("ask_user_question")
}

/// 从 `ask_user_question` 工具参数中容错提取题目列表（流式 `args == null` 时返回空列表）。
pub fn parse_questions_from_args(args: &serde_json::Value) -> Vec<Question> {
    let Some(raw) = args.get("questions") else {
        return Vec::new();
    };
    serde_json::from_value::<Vec<Question>>(raw.clone()).unwrap_or_default()
}

/// 从 `ask_user_question` 工具结果提取结构化答案：优先读 `metadata.answer_json`，回退正文 JSON。
pub fn parse_answer_from_output(output: &ToolOutput) -> Option<AskUserAnswer> {
    if let Some(meta) = output.metadata.get("answer_json")
        && let Ok(ans) = serde_json::from_value::<AskUserAnswer>(meta.clone())
    {
        return Some(ans);
    }
    output.content.iter().find_map(|block| match block {
        ContentBlock::Text { text } => serde_json::from_str::<AskUserAnswer>(text.trim()).ok(),
        _ => None,
    })
}

/// 判断用户回答是否全部为空（对应「跳过全部」语义）。
pub fn is_empty_answer(answer: &AskUserAnswer) -> bool {
    answer.answers.iter().all(|a| {
        a.selected.is_empty() && a.custom.as_deref().map(str::trim).unwrap_or("").is_empty()
    })
}

/// 综合 `is_error` 与 `ToolOutput` 判定问题选项卡最终状态、答案与错误原因。
pub fn classify_question_output(
    is_error: bool,
    output: &ToolOutput,
) -> (QuestionCardStatus, Option<AskUserAnswer>, Option<String>) {
    if is_error {
        let err_text = output
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.trim()),
                _ => None,
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let lower = err_text.to_ascii_lowercase();
        let status = if lower.contains("timed out")
            || lower.contains("timeout")
            || err_text.contains("超时")
        {
            QuestionCardStatus::TimedOut
        } else {
            QuestionCardStatus::Cancelled
        };
        let msg = (!err_text.is_empty()).then_some(err_text);
        return (status, None, msg);
    }

    if let Some(ans) = parse_answer_from_output(output) {
        let status = if is_empty_answer(&ans) {
            QuestionCardStatus::Skipped
        } else {
            QuestionCardStatus::Answered
        };
        return (status, Some(ans), None);
    }

    (QuestionCardStatus::Answered, None, None)
}

/// 实时流 `ToolCallBegin`：写入初始 `Pending` 状态的问题选项卡到目标 Turn。
pub fn begin_question_card(
    turns: &mut Vec<Turn>,
    turn_id: &str,
    call_id: &str,
    args: &serde_json::Value,
) {
    let questions = parse_questions_from_args(args);
    append_item(
        turns,
        turn_id,
        TurnItem::QuestionCard {
            call_id: call_id.to_string(),
            request_id: None,
            questions,
            status: QuestionCardStatus::Pending,
            answers: None,
            error_message: None,
            elapsed_ms: None,
        },
    );
}

/// 实时流 `EventMsg::AskUserQuestion`：回填完整题干与 `request_id`（若尚未建卡则补建）。
pub fn attach_question_request(
    turns: &mut Vec<Turn>,
    turn_id: &str,
    request_id: &str,
    questions: &[Question],
) {
    if let Some(turn) = turns.iter_mut().rev().find(|t| t.id == turn_id) {
        for item in turn.items.iter_mut().rev() {
            if let TurnItem::QuestionCard {
                request_id: item_req,
                questions: item_qs,
                status,
                ..
            } = item
                && (item_req.as_deref() == Some(request_id)
                    || (item_req.is_none() && *status == QuestionCardStatus::Pending))
            {
                *item_req = Some(request_id.to_string());
                if !questions.is_empty() {
                    *item_qs = questions.to_vec();
                }
                return;
            }
        }
    }
    append_item(
        turns,
        turn_id,
        TurnItem::QuestionCard {
            call_id: format!("qreq:{request_id}"),
            request_id: Some(request_id.to_string()),
            questions: questions.to_vec(),
            status: QuestionCardStatus::Pending,
            answers: None,
            error_message: None,
            elapsed_ms: None,
        },
    );
}

/// 用户点击提交/跳过时立即乐观更新历史消息流内对应问题选项卡状态。
pub fn apply_optimistic_question_response(
    turns: &mut [Turn],
    request_id: &str,
    answers: &AskUserAnswer,
) {
    let next_status = if is_empty_answer(answers) {
        QuestionCardStatus::Skipped
    } else {
        QuestionCardStatus::Answered
    };
    for turn in turns.iter_mut().rev() {
        for item in turn.items.iter_mut().rev() {
            if let TurnItem::QuestionCard {
                request_id: req_id,
                status,
                answers: saved_ans,
                ..
            } = item
                && req_id.as_deref() == Some(request_id)
            {
                *status = next_status;
                *saved_ans = Some(answers.clone());
                return;
            }
        }
    }
}

/// 在条目前缀内将匹配 `call_id` 的问题选项卡与 `ToolOutput` 合并；返回是否已消耗该结果。
pub fn merge_question_tool_output(
    items: &mut [TurnItem],
    call_id: &str,
    is_error: bool,
    output: &ToolOutput,
    final_args: Option<&serde_json::Value>,
    allow_pending_fallback: bool,
) -> bool {
    let looks_like_q_output = output.metadata.get("answer_json").is_some()
        || (is_error
            && output.content.iter().any(|b| {
                matches!(
                    b,
                    ContentBlock::Text { text } if text.contains("ask_user_question")
                )
            }))
        || final_args.and_then(|a| a.get("questions")).is_some();

    let pos = items
        .iter()
        .rposition(|it| matches!(it, TurnItem::QuestionCard { call_id: cid, .. } if cid == call_id))
        .or_else(|| {
            if allow_pending_fallback && looks_like_q_output {
                items.iter().rposition(|it| {
                    matches!(
                        it,
                        TurnItem::QuestionCard { call_id: cid, .. } if cid.starts_with("qreq:")
                    )
                })
            } else {
                None
            }
        });

    let Some(idx) = pos else {
        return false;
    };
    let (next_status, next_ans, err_msg) = classify_question_output(is_error, output);
    if let TurnItem::QuestionCard {
        call_id: cid,
        questions,
        status,
        answers,
        error_message,
        elapsed_ms,
        ..
    } = &mut items[idx]
    {
        if cid.starts_with("qreq:") && !call_id.is_empty() {
            *cid = call_id.to_string();
        }
        if questions.is_empty()
            && let Some(args) = final_args
        {
            let parsed = parse_questions_from_args(args);
            if !parsed.is_empty() {
                *questions = parsed;
            }
        }
        *status = next_status;
        if next_ans.is_some() {
            *answers = next_ans;
        }
        *error_message = err_msg;
        *elapsed_ms = Some(output.elapsed_ms);
    }
    true
}

/// 实时流 `ToolCallEnd` 时在 Turn 列表中查找并收口对应 `QuestionCard`。
pub fn complete_question_card(
    turns: &mut [Turn],
    turn_id: &str,
    call_id: &str,
    is_error: bool,
    output: &ToolOutput,
    final_args: Option<&serde_json::Value>,
) -> bool {
    if let Some(turn) = turns.iter_mut().rev().find(|t| t.id == turn_id)
        && merge_question_tool_output(&mut turn.items, call_id, is_error, output, final_args, true)
    {
        return true;
    }
    for turn in turns.iter_mut().rev() {
        if merge_question_tool_output(
            &mut turn.items,
            call_id,
            is_error,
            output,
            final_args,
            false,
        ) {
            return true;
        }
    }
    false
}

/// 收口条目列表里所有仍处于 `Pending` 的问题选项卡（Turn 中止或历史回放未闭合时使用）。
pub fn close_pending_question_cards(items: &mut [TurnItem], next_status: QuestionCardStatus) {
    for item in items.iter_mut() {
        if let TurnItem::QuestionCard { status, .. } = item
            && *status == QuestionCardStatus::Pending
        {
            *status = next_status;
        }
    }
}

/// 根据 `InteractionResolved` 终结事件同步更新仍挂起的问题选项卡终态（超时/取消/中断）。
pub fn resolve_question_by_outcome(
    turns: &mut [Turn],
    request_id: &str,
    outcome: zhuye_protocol::event_msg::InteractionOutcome,
) {
    use zhuye_protocol::event_msg::InteractionOutcome;
    let next = match outcome {
        InteractionOutcome::Answered => return,
        InteractionOutcome::Expired => QuestionCardStatus::TimedOut,
        InteractionOutcome::Cancelled
        | InteractionOutcome::Interrupted
        | InteractionOutcome::ChannelClosed => QuestionCardStatus::Cancelled,
    };
    for turn in turns.iter_mut().rev() {
        for item in turn.items.iter_mut().rev() {
            if let TurnItem::QuestionCard {
                request_id: req_id,
                status,
                ..
            } = item
                && req_id.as_deref() == Some(request_id)
                && *status == QuestionCardStatus::Pending
            {
                *status = next;
                return;
            }
        }
    }
}
