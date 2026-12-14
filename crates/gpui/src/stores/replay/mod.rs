//! Rollout JSONL 记录流重放重构器（对齐 `src/stores/replay.ts`）。

pub(super) mod replay_reconcile;
#[cfg(test)]
mod replay_tests;

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::item::FileRange;
use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord, ToolOutput};

use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::policy::is_image_marker_text;
use crate::stores::reducer::parse_todos_from_metadata;
use crate::stores::replay_reconcile::{
    apply_replayed_lifecycle_record, finalize_replayed_turn, set_replayed_tool_status,
};
use crate::stores::turns::{summarize_args, summarize_tool_output_value};
use crate::stores::turns_question::{
    is_ask_question_tool, merge_question_tool_output, parse_questions_from_args,
};
use crate::stores::types::{
    CompactionStats, PlanDocState, PlanDocStatus, TodoItemState, TokenSnapshot, TokenState,
    ToolCallStatus, Turn, TurnItem, TurnRunStatus, UserAttachmentMeta,
};

static INJECTED_BLOCK_RE: OnceLock<Regex> = OnceLock::new();
static FILE_MENTION_RE: OnceLock<Regex> = OnceLock::new();

/// 从 rollout 记录流提取最后一份 plan 终稿（对齐 `planFromRollout`）。
pub fn plan_from_rollout(records: &[RolloutRecord]) -> Option<PlanDocState> {
    let mut plan = None;
    for record in records {
        if let RolloutRecord::PlanReady {
            plan_id,
            markdown,
            path,
            ..
        } = record
        {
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
    }
    plan
}

/// 从 rollout 记录流提取最后一次成功 `TodoWrite` 写入的待办清单。
pub fn todos_from_rollout(records: &[RolloutRecord]) -> Vec<TodoItemState> {
    let mut todo_call_ids = std::collections::HashSet::new();
    let mut latest = Vec::new();
    for record in records {
        let RolloutRecord::Message { content, .. } = record else {
            continue;
        };
        let Some(blocks) = content.as_array() else {
            continue;
        };
        for raw in blocks {
            if let Ok(block) = serde_json::from_value::<ContentBlock>(raw.clone()) {
                match block {
                    ContentBlock::ToolUse { id, name, .. } if name == "TodoWrite" => {
                        todo_call_ids.insert(id);
                    }
                    ContentBlock::ToolResult { call_id, output }
                        if !output.is_error && todo_call_ids.contains(&call_id) =>
                    {
                        if let Some(parsed) = parse_todos_from_metadata(&output.metadata) {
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

/// 从强类型 [`RolloutRecord`] 切片构造回合列表与压缩统计（对齐 `turnsFromRollout`）。
pub fn turns_from_rollout(records: &[RolloutRecord]) -> (Vec<Turn>, CompactionStats) {
    let mut turns: Vec<Turn> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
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
                strategy,
                removed_count,
                ..
            } => {
                compactions.count += 1;
                compactions.removed_messages += *removed_count;
                compactions.last = Some(format!("{strategy}: {removed_count} msgs"));
            }
            other => {
                let _ = apply_replayed_lifecycle_record(&mut turns, &mut index, other);
            }
        }
    }

    for turn in &mut turns {
        finalize_replayed_turn(turn);
    }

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

/// 从 rollout 记录流重构会话累计 Token 用量与缓存状态（使切换回历史会话时底栏与检查器仍显示准确命中与用量）。
pub fn tokens_from_rollout(records: &[RolloutRecord]) -> Option<TokenState> {
    let mut meta_model: Option<String> = None;
    let mut out: Option<TokenState> = None;
    for record in records {
        match record {
            RolloutRecord::SessionMeta { model, .. } => {
                if !model.is_empty() {
                    meta_model = Some(model.clone());
                }
            }
            RolloutRecord::TokenCount {
                usage,
                cost_usd,
                model,
                provider,
                ..
            } => {
                let usage = usage.repair_unfolded_cache_segments();
                let snap = TokenSnapshot {
                    input: usage.input_tokens,
                    output: usage.output_tokens,
                    cached: usage.cached_tokens,
                    cache_write: usage.cache_write_tokens,
                    total: usage.total_tokens,
                    cost_usd: *cost_usd,
                };
                let state = out.get_or_insert_with(TokenState::default);
                state.turn = snap;
                state.session_total = state
                    .session_total
                    .saturating_add(u64::from(usage.total_tokens));
                if let Some(cost) = cost_usd {
                    state.session_cost += *cost;
                }
                state.last_call_input = usage.input_tokens;
                state.last_call_cached = Some(usage.cached_tokens);
                state.last_call_cache_write = Some(usage.cache_write_tokens);
                if usage.input_tokens > 0 || usage.total_tokens > 0 {
                    let seq = state.history.last().map_or(1, |p| p.seq + 1);
                    state.history.push(crate::stores::types::TokenPoint {
                        seq,
                        input: usage.input_tokens,
                        cached: usage.cached_tokens,
                        at: 0,
                    });
                    if state.history.len() > 240 {
                        let excess = state.history.len() - 240;
                        state.history.drain(0..excess);
                    }
                }
                if provider.is_some() {
                    state.last_provider = provider.clone();
                }
                if model.is_some() {
                    state.last_model = model.clone();
                }
                let model_key = model
                    .clone()
                    .or_else(|| meta_model.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                let bucket = state.by_model.entry(model_key).or_default();
                bucket.input = bucket.input.saturating_add(u64::from(usage.input_tokens));
                bucket.output = bucket.output.saturating_add(u64::from(usage.output_tokens));
                bucket.cached = bucket.cached.saturating_add(u64::from(usage.cached_tokens));
                bucket.cache_write = bucket
                    .cache_write
                    .saturating_add(u64::from(usage.cache_write_tokens));
                bucket.total = bucket.total.saturating_add(u64::from(usage.total_tokens));
                bucket.cost_usd += cost_usd.unwrap_or(0.0);
                bucket.calls = bucket.calls.saturating_add(1);
            }
            _ => {}
        }
    }
    if let Some(state) = out.as_mut()
        && state.last_model.is_none()
    {
        state.last_model = meta_model;
    }
    out
}
