//! Rollout JSONL 记录流重放重构器（对齐 `src/stores/replay.ts`）。

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::item::FileRange;
use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord};

use crate::stores::policy::is_image_marker_text;
use crate::stores::reducer_helpers::parse_todos_from_metadata;
use crate::stores::turns::{summarize_args, summarize_tool_output_value};
use crate::stores::types::{
    CompactionStats, PlanDocState, PlanDocStatus, TodoItemState, ToolCallStatus, Turn, TurnItem,
    TurnRunStatus, UserAttachmentMeta,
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

/// 从 JSON 值切片重放回合列表与压缩统计（兼容服务层 JSONL 重放返回）。
pub fn turns_from_rollout_values(records: &[serde_json::Value]) -> (Vec<Turn>, CompactionStats) {
    let typed: Vec<RolloutRecord> = records
        .iter()
        .filter_map(|v| serde_json::from_value::<RolloutRecord>(v.clone()).ok())
        .collect();
    turns_from_rollout(&typed)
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
                let items = content_to_items(content, *role);
                if items.is_empty() {
                    continue;
                }
                let tid = turn_id.to_string();
                let slot = *index.entry(tid.clone()).or_insert_with(|| {
                    let pos = turns.len();
                    turns.push(Turn {
                        id: tid.clone(),
                        rollout_id: Some(tid),
                        items: Vec::new(),
                        status: TurnRunStatus::Done,
                        tokens: None,
                        duration_ms: None,
                        completed_at: None,
                        complete_status: None,
                    });
                    pos
                });
                turns[slot].items.extend(items);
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
            _ => {}
        }
    }

    (turns, compactions)
}

/// 从单条消息 `content`（纯文本或 `ContentBlock` 数组）提取可视化 [`TurnItem`] 列表。
pub fn content_to_items(content: &serde_json::Value, role: MessageRole) -> Vec<TurnItem> {
    if !matches!(role, MessageRole::User | MessageRole::Assistant) {
        return Vec::new();
    }

    if let Some(raw) = content.as_str() {
        let cleaned = strip_injected_system_blocks(raw);
        if cleaned.is_empty() {
            return Vec::new();
        }
        return vec![text_item(role, cleaned)];
    }

    let Some(blocks) = content.as_array() else {
        return Vec::new();
    };

    let mut items: Vec<TurnItem> = Vec::new();
    let mut pending_image_source: Option<String> = None;

    for raw_block in blocks {
        if let Ok(block) = serde_json::from_value::<ContentBlock>(raw_block.clone()) {
            push_typed_block(block, role, &mut items, &mut pending_image_source);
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
            let summary = summarize_tool_output_value(output);
            let is_error = output
                .get("is_error")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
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

    items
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
            let summary = summarize_args(&args, Some(&name));
            items.push(TurnItem::ToolCall {
                tool_name: name,
                args_summary: summary,
                call_id: id,
                status: ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            });
        }
        ContentBlock::ToolResult { call_id, output } => {
            if call_id.is_empty() {
                return;
            }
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

/// 剥除引擎在用户消息内注入的 `<system-reminder>...</system-reminder>` 环境片段。
pub fn strip_injected_system_blocks(text: &str) -> String {
    if !text.contains("<system-reminder>") {
        return text.trim().to_string();
    }
    let re = INJECTED_BLOCK_RE.get_or_init(|| {
        Regex::new(r"(?s)<system-reminder>.*?</system-reminder>").expect("valid reminder regex")
    });
    re.replace_all(text, "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::TurnId;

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
}
