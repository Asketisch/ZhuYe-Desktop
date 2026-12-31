//! Rollout JSONL 记录流重放重构器（对齐 `src/stores/replay.ts`）。

pub(super) mod replay_reconcile;
#[cfg(test)]
mod replay_tests;
mod replay_tokens;

pub use replay_tokens::tokens_from_rollout;

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;
use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::item::FileRange;
use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord, ToolOutput};

use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::policy::is_image_marker_text;
use crate::stores::reducer::parse_todos_from_metadata;
use crate::stores::replay_reconcile::{
    apply_replayed_lifecycle_record, finalize_replayed_turns, set_replayed_tool_status,
};
use crate::stores::turns::{summarize_args, summarize_tool_output_value};
use crate::stores::turns_question::{
    is_ask_question_tool, merge_question_tool_output, parse_questions_from_args,
};
use crate::stores::types::{
    CompactionStats, PlanDocState, PlanDocStatus, TodoItemState, ToolCallStatus, Turn, TurnItem,
    TurnRunStatus, UserAttachmentMeta,
};

static INJECTED_BLOCK_RE: OnceLock<Regex> = OnceLock::new();
static FILE_MENTION_RE: OnceLock<Regex> = OnceLock::new();

/// 从 rollout 记录流提取最后一份 plan 终稿（对齐 `planFromRollout`，兼容 `PlanRejected`）。
pub fn plan_from_rollout(records: &[RolloutRecord]) -> Option<PlanDocState> {
    let mut plan: Option<PlanDocState> = None;
    for record in records {
        match record {
            RolloutRecord::PlanReady {
                plan_id,
                markdown,
                path,
                ..
            } => {
                if markdown.is_empty() {
                    continue;
                }
                plan = Some(PlanDocState {
                    plan_id: plan_id.to_string(),
                    markdown: markdown.clone(),
                    path: path.as_ref().map(|p| p.display().to_string()),
                    status: PlanDocStatus::Ready,
                });
            }
            RolloutRecord::PlanRejected { plan_id, .. } => {
                if let Some(p) = plan.as_mut()
                    && p.plan_id == plan_id.to_string()
                {
                    p.status = PlanDocStatus::Rejected;
                }
            }
            _ => {}
        }
    }
    plan
}

/// 从 rollout 记录流提取最后一次成功 `TodoWrite` 写入的待办清单。
pub fn todos_from_rollout(records: &[RolloutRecord]) -> Vec<TodoItemState> {
    let mut todo_call_ids = std::collections::HashSet::new();
    let mut todo_args: HashMap<String, Vec<TodoItemState>> = HashMap::new();
    let mut latest = Vec::new();
    for record in records {
        let RolloutRecord::Message { content, .. } = record else {
            continue;
        };
        let Some(blocks) = content.as_array() else {
            continue;
        };
        for raw in blocks {
            if let Ok(block) = ContentBlock::deserialize(raw) {
                match block {
                    ContentBlock::ToolUse { id, name, args } if name == "TodoWrite" => {
                        if let Some(parsed) = parse_todos_from_metadata(&args) {
                            todo_args.insert(id.clone(), parsed);
                        }
                        todo_call_ids.insert(id);
                    }
                    ContentBlock::ToolResult { call_id, output }
                        if !output.is_error && todo_call_ids.contains(&call_id) =>
                    {
                        if let Some(parsed) = parse_todos_from_metadata(&output.metadata)
                            .or_else(|| todo_args.remove(&call_id))
                        {
                            latest = parsed;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    latest
}

fn parse_compaction_strategy(raw: &str) -> zhuye_protocol::event_msg::ContextCompactedStrategy {
    use zhuye_protocol::event_msg::ContextCompactedStrategy;
    match raw {
        "microcompact" => ContextCompactedStrategy::Microcompact,
        "smart_prune" => ContextCompactedStrategy::SmartPrune,
        "llm_summarize" => ContextCompactedStrategy::LlMSummarize,
        _ => ContextCompactedStrategy::Noop,
    }
}

/// 从强类型 [`RolloutRecord`] 切片构造回合列表与压缩统计（对齐 `turnsFromRollout`）。
pub fn turns_from_rollout(records: &[RolloutRecord]) -> (Vec<Turn>, CompactionStats) {
    turns_from_rollout_with_live(records, false)
}

/// 构造回合列表并结合宿主机运行态决定最后一轮是否保持 `Streaming`。
pub fn turns_from_rollout_with_live(
    records: &[RolloutRecord],
    live_running: bool,
) -> (Vec<Turn>, CompactionStats) {
    let mut turns: Vec<Turn> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut disposed_turns: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut compactions = CompactionStats::default();

    for record in records {
        match record {
            RolloutRecord::Message {
                turn_id,
                role,
                content,
            } => {
                let tid = turn_id.to_string();
                if let Some(&slot) = index.get(&tid) {
                    append_rollout_content(content, *role, &mut turns[slot].items);
                } else {
                    let mut items = Vec::new();
                    append_rollout_content(content, *role, &mut items);
                    if items.is_empty()
                        && *role == MessageRole::User
                        && content_has_goal_continuation(content)
                    {
                        // 若整条用户落盘消息仅由 `/goal` 自动续跑指令构成，对齐实时流展示只留轻提示而非伪用户气泡
                        items.push(TurnItem::SystemNote {
                            text: "Goal 校验未通过，自动进入下一轮继续执行".to_string(),
                        });
                    }
                    if items.is_empty() {
                        continue;
                    }
                    let slot = turns.len();
                    turns.push(Turn {
                        id: tid.clone(),
                        rollout_id: Some(tid.clone()),
                        items,
                        status: TurnRunStatus::Done,
                        tokens: None,
                        duration_ms: None,
                        completed_at: None,
                        complete_status: None,
                    });
                    index.insert(tid, slot);
                }
            }
            RolloutRecord::Compaction {
                turn_id,
                strategy,
                removed_count,
                before_tokens,
                after_tokens,
                ..
            } => {
                let parsed_strategy = parse_compaction_strategy(strategy);
                let saved = u64::from(before_tokens.saturating_sub(*after_tokens));
                compactions.count += 1;
                compactions.removed_messages += *removed_count;
                compactions.tokens_saved += saved;
                compactions.last = Some(format!("{strategy}: {removed_count} msgs"));
                if compactions.records.len() >= 64 {
                    compactions.records.remove(0);
                }
                compactions
                    .records
                    .push(crate::stores::types::CompactionRecord {
                        strategy: parsed_strategy,
                        removed_messages: *removed_count,
                        before_tokens: *before_tokens,
                        after_tokens: *after_tokens,
                        at: 0,
                    });
                let tid = turn_id.to_string();
                let banner = TurnItem::CompactionBanner {
                    strategy: parsed_strategy,
                    removed_messages: *removed_count,
                    before_tokens: *before_tokens,
                    after_tokens: *after_tokens,
                };
                if let Some(&slot) = index.get(&tid) {
                    turns[slot].items.push(banner);
                } else {
                    let slot = turns.len();
                    turns.push(Turn {
                        id: tid.clone(),
                        rollout_id: Some(tid.clone()),
                        items: vec![banner],
                        status: TurnRunStatus::Done,
                        tokens: None,
                        duration_ms: None,
                        completed_at: None,
                        complete_status: None,
                    });
                    index.insert(tid, slot);
                }
            }
            other => {
                if let RolloutRecord::InputDisposition { turn_id, .. } = other {
                    disposed_turns.insert(turn_id.to_string());
                }
                let _ = apply_replayed_lifecycle_record(&mut turns, &mut index, other);
            }
        }
    }

    finalize_replayed_turns(&mut turns, &disposed_turns, live_running);

    (turns, compactions)
}

/// 从单条消息 `content`（纯文本或 `ContentBlock` 数组）提取可视化 [`TurnItem`] 列表。
pub fn content_to_items(content: &serde_json::Value, role: MessageRole) -> Vec<TurnItem> {
    let mut items = Vec::new();
    append_rollout_content(content, role, &mut items);
    items
}

fn append_rollout_content(
    content: &serde_json::Value,
    role: MessageRole,
    items: &mut Vec<TurnItem>,
) {
    if !matches!(
        role,
        MessageRole::User | MessageRole::Assistant | MessageRole::Tool
    ) {
        return;
    }

    if let Some(raw) = content.as_str() {
        if role == MessageRole::Tool {
            return;
        }
        let cleaned = strip_injected_system_blocks(raw);
        if !cleaned.is_empty() {
            items.push(text_item(role, cleaned));
        }
        return;
    }

    let Some(blocks) = content.as_array() else {
        return;
    };

    let mut pending_image_source: Option<String> = None;

    for raw_block in blocks {
        if let Ok(block) = serde_json::from_value::<ContentBlock>(raw_block.clone()) {
            if role == MessageRole::Tool && !matches!(block, ContentBlock::ToolResult { .. }) {
                continue;
            }
            push_typed_block(block, role, items, &mut pending_image_source);
            continue;
        }
        // 前向/松散 JSON 回退读取。
        let Some(kind) = raw_block.get("type").and_then(|v| v.as_str()) else {
            continue;
        };
        if kind == "tool_result" {
            let call_id = raw_block
                .get("call_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if call_id.is_empty() {
                continue;
            }
            let output = raw_block.get("output").unwrap_or(&serde_json::Value::Null);
            if let Ok(typed_out) = serde_json::from_value::<ToolOutput>(output.clone())
                && merge_question_tool_output(
                    items,
                    call_id,
                    typed_out.is_error,
                    &typed_out,
                    None,
                    false,
                )
            {
                continue;
            }
            let summary = summarize_tool_output_value(output);
            let is_error = output
                .get("is_error")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            set_replayed_tool_status(
                items,
                call_id,
                if is_error {
                    ToolCallStatus::Error
                } else {
                    ToolCallStatus::Done
                },
            );
            if !summary.text.is_empty() || summary.diff.is_some() || is_error {
                items.push(TurnItem::ToolOutput {
                    call_id: call_id.to_string(),
                    text: summary.text,
                    diff: summary.diff,
                    path: summary.path,
                    is_error,
                    child_id: None,
                    elapsed_ms: None,
                });
            }
        }
    }
}

fn push_typed_block(
    block: ContentBlock,
    role: MessageRole,
    items: &mut Vec<TurnItem>,
    pending_image_source: &mut Option<String>,
) {
    match block {
        ContentBlock::Text { text } => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return;
            }
            let cleaned = strip_injected_system_blocks(trimmed);
            if cleaned.is_empty() {
                return;
            }
            if role == MessageRole::User && is_image_marker_text(&cleaned) {
                *pending_image_source = Some(cleaned);
                return;
            }
            let mention_re = FILE_MENTION_RE.get_or_init(|| {
                Regex::new(r"^@(\S+?)(?::L(\d+)-L(\d+))?$").expect("valid mention regex")
            });
            if role == MessageRole::User
                && let Some(caps) = mention_re.captures(&cleaned)
            {
                let path = caps[1].to_string();
                let range = match (
                    caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok()),
                    caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok()),
                ) {
                    (Some(start), Some(end)) => Some(FileRange {
                        start_line: start,
                        end_line: end,
                    }),
                    _ => None,
                };
                push_attachment(items, UserAttachmentMeta::File { path, range });
                return;
            }
            *pending_image_source = None;
            items.push(text_item(role, cleaned));
        }
        ContentBlock::Image { data, mime_type } => {
            let encoded = base64_encode(&data);
            push_attachment(
                items,
                UserAttachmentMeta::Image {
                    src: format!("data:{mime_type};base64,{encoded}"),
                    mime: mime_type,
                    source: pending_image_source.take(),
                },
            );
        }
        ContentBlock::ToolUse { id, name, args } => {
            if id.is_empty() {
                return;
            }
            if is_ask_question_tool(&name) {
                items.push(TurnItem::QuestionCard {
                    call_id: id,
                    request_id: None,
                    questions: parse_questions_from_args(&args),
                    status: QuestionCardStatus::Pending,
                    answers: None,
                    error_message: None,
                    elapsed_ms: None,
                });
                return;
            }
            let summary = summarize_args(&args, Some(&name));
            items.push(TurnItem::ToolCall {
                tool_name: name,
                args_summary: summary,
                call_id: id,
                status: ToolCallStatus::Running,
                child_id: None,
                args_stream: None,
                output_stream: None,
            });
        }
        ContentBlock::ToolResult { call_id, output } => {
            if call_id.is_empty() {
                return;
            }
            if merge_question_tool_output(items, &call_id, output.is_error, &output, None, false) {
                return;
            }
            set_replayed_tool_status(
                items,
                &call_id,
                if output.is_error {
                    ToolCallStatus::Error
                } else {
                    ToolCallStatus::Done
                },
            );
            let summary = crate::stores::turns::summarize_tool_output(&output);
            if summary.text.is_empty() && summary.diff.is_none() && !output.is_error {
                return;
            }
            items.push(TurnItem::ToolOutput {
                call_id,
                text: summary.text,
                diff: summary.diff,
                path: summary.path,
                is_error: output.is_error,
                child_id: None,
                elapsed_ms: Some(output.elapsed_ms),
            });
        }
        ContentBlock::Diff { .. } => {}
    }
}

fn push_attachment(items: &mut Vec<TurnItem>, meta: UserAttachmentMeta) {
    if let Some(TurnItem::UserAttachments { attachments }) = items.last_mut() {
        attachments.push(meta);
    } else {
        items.push(TurnItem::UserAttachments {
            attachments: vec![meta],
        });
    }
}

fn text_item(role: MessageRole, text: String) -> TurnItem {
    match role {
        MessageRole::User => TurnItem::UserText { text },
        _ => TurnItem::AssistantText {
            text,
            streaming: false,
        },
    }
}

/// 剥除引擎在用户消息内注入的 `<system-reminder>...</system-reminder>` 片段及历史未加标签的 `/goal` 续跑文本。
pub fn strip_injected_system_blocks(text: &str) -> String {
    let stripped = if !text.contains("<system-reminder>") {
        text.trim().to_string()
    } else {
        let re = INJECTED_BLOCK_RE.get_or_init(|| {
            Regex::new(r"(?s)<system-reminder>.*?</system-reminder>").expect("valid reminder regex")
        });
        re.replace_all(text, "").trim().to_string()
    };
    if zhuye_desktop_host::domain::session_title::is_legacy_goal_continuation(&stripped) {
        String::new()
    } else {
        stripped
    }
}

/// 检查落盘内容数组是否包含 `/goal` 内部自动续跑指令。
fn content_has_goal_continuation(content: &serde_json::Value) -> bool {
    content.as_array().is_some_and(|blocks| {
        blocks.iter().any(|b| {
            b.get("text").and_then(|v| v.as_str()).is_some_and(
                zhuye_desktop_host::domain::session_title::contains_goal_continuation_marker,
            )
        })
    })
}
