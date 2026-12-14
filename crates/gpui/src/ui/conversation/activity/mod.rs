//! 回合消息分组归并（对齐 `activityGrouping.ts`）与单轮文件改动提取（对齐 `turnChanges.ts`）。

pub mod activity_rows;
pub mod activity_summary;
#[cfg(all(test, feature = "test-support"))]
mod activity_tests;

use std::collections::{BTreeMap, HashMap};

use zhuye_protocol::event_msg::WorkspaceChangesEvent;
use zhuye_protocol::{AskUserAnswer, Question};

use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::types::{ToolCallStatus, Turn, TurnItem, UserAttachmentMeta};

/// 一组配对后的工具调用 + 输出行。
#[derive(Debug, Clone)]
pub struct ActivityStep {
    pub call_id: String,
    pub tool_name: String,
    pub args_summary: String,
    pub status: ToolCallStatus,
    pub output_text: Option<String>,
    pub diff: Option<String>,
    pub path: Option<String>,
    pub elapsed_ms: Option<u64>,
    pub is_error: bool,
}

/// 活动聚合组内单段推理思考的摘要与起止计时。
#[derive(Debug, Clone)]
pub struct ActivityThinking {
    pub index: usize,
    pub text: String,
    pub variant: zhuye_protocol::ThinkingDeltaKind,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
}

/// 活动聚合组内的有序步骤成员（思考或工具调用）。
#[derive(Debug, Clone)]
pub enum ActivityEntry {
    Thinking(ActivityThinking),
    Tool(ActivityStep),
}

/// 分组归并后的消息流渲染单元。
#[derive(Debug, Clone)]
pub enum GroupedTurnBlock {
    UserText {
        text: String,
    },
    UserAttachments {
        attachments: Vec<UserAttachmentMeta>,
    },
    Thinking {
        index: usize,
        text: String,
        variant: zhuye_protocol::ThinkingDeltaKind,
        started_at: Option<u64>,
        ended_at: Option<u64>,
    },
    ActivityGroup {
        key: String,
        entries: Vec<ActivityEntry>,
    },
    AssistantMarkdown {
        index: usize,
        text: String,
        streaming: bool,
    },
    SubagentNote {
        child_id: String,
        role: String,
        text: String,
    },
    SystemNote {
        text: String,
    },
    Error {
        code: String,
        message: String,
    },
    Compaction {
        removed_messages: usize,
        before_tokens: u32,
        after_tokens: u32,
    },
    PlanDraft {
        draft_id: String,
        markdown: String,
    },
    QuestionCard {
        call_id: String,
        questions: Vec<Question>,
        status: QuestionCardStatus,
        answers: Option<AskUserAnswer>,
        error_message: Option<String>,
        elapsed_ms: Option<u64>,
    },
}

type ToolOutputMeta = (String, Option<String>, Option<String>, bool, Option<u64>);

/// 将单轮零散的 `Thinking`/`ToolCall`/`ToolOutput` 归并成紧凑活动分组：
/// 相邻或交替出现的思考与工具调用合并到同一外部可折叠区域，不互相打断。
pub fn group_turn_items(turn: &Turn) -> Vec<GroupedTurnBlock> {
    let mut outputs_by_call: HashMap<&str, ToolOutputMeta> = HashMap::new();
    for item in &turn.items {
        if let TurnItem::ToolOutput {
            call_id,
            text,
            diff,
            path,
            is_error,
            elapsed_ms,
            ..
        } = item
        {
            outputs_by_call.insert(
                call_id.as_str(),
                (
                    text.clone(),
                    diff.clone(),
                    path.clone(),
                    *is_error,
                    *elapsed_ms,
                ),
            );
        }
    }

    let mut out = Vec::new();
    let mut pending_entries: Vec<ActivityEntry> = Vec::new();
    let mut group_seq = 0usize;

    let flush_entries =
        |entries: &mut Vec<ActivityEntry>, out: &mut Vec<GroupedTurnBlock>, seq: &mut usize| {
            if entries.is_empty() {
                return;
            }
            let mut taken = std::mem::take(entries);
            if taken.len() == 1
                && let Some(ActivityEntry::Thinking(th)) = taken.first().cloned()
            {
                taken.clear();
                out.push(GroupedTurnBlock::Thinking {
                    index: th.index,
                    text: th.text,
                    variant: th.variant,
                    started_at: th.started_at,
                    ended_at: th.ended_at,
                });
                return;
            }
            out.push(GroupedTurnBlock::ActivityGroup {
                key: format!("{}:act:{}", turn.id, *seq),
                entries: taken,
            });
            *seq += 1;
        };

    for (idx, item) in turn.items.iter().enumerate() {
        match item {
            TurnItem::UserText { text } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::UserText { text: text.clone() });
            }
            TurnItem::UserAttachments { attachments } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::UserAttachments {
                    attachments: attachments.clone(),
                });
            }
            TurnItem::Thinking {
                text,
                variant,
                started_at,
                ended_at,
                ..
            } => {
                // 思考不打断前后工具段，统一并入当前活动聚合组。
                pending_entries.push(ActivityEntry::Thinking(ActivityThinking {
                    index: idx,
                    text: text.clone(),
                    variant: *variant,
                    started_at: *started_at,
                    ended_at: *ended_at,
                }));
            }
            TurnItem::ToolCall {
                tool_name,
                args_summary,
                call_id,
                status,
                args_stream,
                output_stream,
                ..
            } => {
                let matched = outputs_by_call.get(call_id.as_str());
                let summary_text = if !args_summary.trim().is_empty() {
                    args_summary.clone()
                } else {
                    args_stream
                        .as_deref()
                        .map(str::trim)
                        .unwrap_or("")
                        .to_string()
                };
                pending_entries.push(ActivityEntry::Tool(ActivityStep {
                    call_id: call_id.clone(),
                    tool_name: tool_name.clone(),
                    args_summary: summary_text,
                    status: *status,
                    output_text: matched
                        .map(|m| m.0.clone())
                        .or_else(|| output_stream.clone()),
                    diff: matched.and_then(|m| m.1.clone()),
                    path: matched.and_then(|m| m.2.clone()),
                    is_error: matched.is_some_and(|m| m.3) || *status == ToolCallStatus::Error,
                    elapsed_ms: matched.and_then(|m| m.4),
                }));
            }
            TurnItem::ToolOutput { .. } => {
                // 已配对进 ToolCall；跳过重复展开。
            }
            TurnItem::SubagentTool {
                child_id,
                role,
                tool_name,
                call_id,
                done,
                is_error,
            } => {
                let display_name = if role.trim().is_empty() {
                    tool_name.clone()
                } else {
                    format!("{role} · {tool_name}")
                };
                let short_id: String = child_id.chars().take(8).collect();
                let status = if !*done {
                    ToolCallStatus::Running
                } else if *is_error {
                    ToolCallStatus::Error
                } else {
                    ToolCallStatus::Done
                };
                pending_entries.push(ActivityEntry::Tool(ActivityStep {
                    call_id: call_id
                        .clone()
                        .unwrap_or_else(|| format!("sub-{child_id}-{idx}")),
                    tool_name: display_name,
                    args_summary: short_id,
                    status,
                    output_text: None,
                    diff: None,
                    path: None,
                    elapsed_ms: None,
                    is_error: *is_error,
                }));
            }
            TurnItem::AssistantText { text, streaming } => {
                // 空白占位文本不产生可见气泡，避免无意义切碎活动分组。
                if text.trim().is_empty() {
                    continue;
                }
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::AssistantMarkdown {
                    index: idx,
                    text: text.clone(),
                    streaming: *streaming,
                });
            }
            TurnItem::SubagentMessage {
                child_id,
                role,
                text,
            } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::SubagentNote {
                    child_id: child_id.clone(),
                    role: role.clone(),
                    text: text.clone(),
                });
            }
            TurnItem::SystemNote { text } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::SystemNote { text: text.clone() });
            }
            TurnItem::Error { code, message } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::Error {
                    code: code.clone(),
                    message: message.clone(),
                });
            }
            TurnItem::CompactionBanner {
                removed_messages,
                before_tokens,
                after_tokens,
                ..
            } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::Compaction {
                    removed_messages: *removed_messages,
                    before_tokens: *before_tokens,
                    after_tokens: *after_tokens,
                });
            }
            TurnItem::PlanDraft {
                draft_id, markdown, ..
            } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::PlanDraft {
                    draft_id: draft_id.clone(),
                    markdown: markdown.clone(),
                });
            }
            TurnItem::QuestionCard {
                call_id,
                questions,
                status,
                answers,
                error_message,
                elapsed_ms,
                ..
            } => {
                flush_entries(&mut pending_entries, &mut out, &mut group_seq);
                out.push(GroupedTurnBlock::QuestionCard {
                    call_id: call_id.clone(),
                    questions: questions.clone(),
                    status: *status,
                    answers: answers.clone(),
                    error_message: error_message.clone(),
                    elapsed_ms: *elapsed_ms,
                });
            }
        }
    }
    flush_entries(&mut pending_entries, &mut out, &mut group_seq);
    out
}

/// 单轮中某个被改动文件的 diff 摘要（供 `TurnChangesCard` 使用）。
#[derive(Debug, Clone)]
pub struct TurnFileChange {
    pub path: String,
    pub diff: String,
    pub added: usize,
    pub removed: usize,
    pub is_error: bool,
    pub presented: bool,
}

/// 提取单轮所有工具产生的改动文件摘要（按路径去重合并末版 diff）。
pub fn derive_turn_changes(turn: &Turn) -> Vec<TurnFileChange> {
    derive_turn_changes_with_deliverables(turn, None)
}

/// 合并工具输出 diff 与 `EventMsg::WorkspaceChanges` 回合交付物摘要，保留核心交付物标记与局部预览。
pub fn derive_turn_changes_with_deliverables(
    turn: &Turn,
    deliverables: Option<&WorkspaceChangesEvent>,
) -> Vec<TurnFileChange> {
    let mut map: BTreeMap<String, TurnFileChange> = BTreeMap::new();
    for item in &turn.items {
        if let TurnItem::ToolOutput {
            diff: Some(diff),
            path: Some(path),
            is_error,
            ..
        } = item
            && !diff.trim().is_empty()
        {
            let (added, removed) = count_diff_lines(diff);
            map.insert(
                path.clone(),
                TurnFileChange {
                    path: path.clone(),
                    diff: diff.clone(),
                    added,
                    removed,
                    is_error: *is_error,
                    presented: false,
                },
            );
        }
    }
    if let Some(ev) = deliverables {
        for f in &ev.files {
            let is_presented = f.presented || ev.presented_files.iter().any(|p| p == &f.path);
            if let Some(existing) = map.get_mut(&f.path) {
                existing.added = existing.added.max(f.added_lines as usize);
                existing.removed = existing.removed.max(f.deleted_lines as usize);
                existing.presented |= is_presented;
                if existing.diff.trim().is_empty()
                    && let Some(preview) = &f.diff_preview
                {
                    existing.diff = preview.clone();
                }
            } else {
                map.insert(
                    f.path.clone(),
                    TurnFileChange {
                        path: f.path.clone(),
                        diff: f.diff_preview.clone().unwrap_or_default(),
                        added: f.added_lines as usize,
                        removed: f.deleted_lines as usize,
                        is_error: false,
                        presented: is_presented,
                    },
                );
            }
        }
    }
    map.into_values().collect()
}

/// 统计 unified diff 中的新增/删除行数。
pub fn count_diff_lines(diff: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    (added, removed)
}

/// 将前端 UI `Turn.id` 解析为持久化 rollout `turn_id`（实时流式回合两 ID 不同；若尚无 `rollout_id` 则退回原 ID）。
pub fn rollout_or_turn_id(turns: &[Turn], turn_id: &str) -> String {
    turns
        .iter()
        .find(|t| t.id == turn_id)
        .and_then(|t| t.rollout_id.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(turn_id)
        .to_string()
}

/// 编辑历史用户消息时的回退目标计算（对齐 `ChatBinding.tsx::editRewindTargetFor`）。
pub fn edit_rewind_target_for(turns: &[Turn], turn_id: &str) -> Option<(String, String)> {
    let turn = turns.iter().find(|t| t.id == turn_id)?;
    let user_text = turn.items.iter().find_map(|item| match item {
        TurnItem::UserText { text } => Some(text.clone()),
        _ => None,
    })?;
    let target_id = turn
        .rollout_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&turn.id)
        .to_string();
    Some((target_id, user_text))
}
