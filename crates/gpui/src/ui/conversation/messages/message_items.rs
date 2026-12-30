//! 聊天消息流单条非实体子组件（子代理提示 / 系统注释 / 错误卡 / 压缩统计 / 计划草稿）。

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled, div, px};
use zhuye_protocol::TurnStatus;
use zhuye_protocol::event_msg::WorkspaceChangesEvent;

use crate::stores::types::{ToolCallStatus, Turn, TurnItem, TurnRunStatus};
use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{
    GroupedTurnBlock, TurnFileChange, derive_turn_changes_with_deliverables, group_turn_items,
};
use crate::ui::primitives::{badge_pill, tr_vars};

/// 单轮会话派生结果缓存条目（`Arc` 共享归并块与改动列表，避免每帧整列表深拷贝）。
#[derive(Clone)]
pub(crate) struct CachedTurnData {
    pub(crate) fingerprint: u64,
    pub(crate) turn_id: String,
    pub(crate) is_streaming: bool,
    pub(crate) is_aborted: bool,
    pub(crate) complete_status: Option<TurnStatus>,
    pub(crate) blocks: Arc<Vec<GroupedTurnBlock>>,
    pub(crate) changes: Arc<Vec<TurnFileChange>>,
}

fn hash_str_edge(s: &str, h: &mut DefaultHasher) {
    s.len().hash(h);
    let b = s.as_bytes();
    // 修复原因/依据：旧实现仅采样首尾 16 字节导致流式/编辑中段变化指纹撞车漏刷新。
    if b.len() <= 2048 {
        b.hash(h);
    } else {
        let mid = b.len() / 2;
        b[..64].hash(h);
        b[mid - 32..mid + 32].hash(h);
        b[b.len() - 64..].hash(h);
    }
}

fn turn_fingerprint(turn: &Turn, deliverables: Option<&WorkspaceChangesEvent>) -> u64 {
    let mut h = DefaultHasher::new();
    turn.id.hash(&mut h);
    turn.rollout_id.hash(&mut h);
    (match turn.status {
        TurnRunStatus::Streaming => 0u8,
        TurnRunStatus::Done => 1u8,
        TurnRunStatus::Aborted => 2u8,
    })
    .hash(&mut h);
    (match turn.complete_status {
        None => 0u8,
        Some(TurnStatus::Success) => 1u8,
        Some(TurnStatus::MaxIterations) => 2u8,
        Some(TurnStatus::TokenBudgetExceeded) => 3u8,
        Some(TurnStatus::Stopped) => 4u8,
    })
    .hash(&mut h);
    turn.items.len().hash(&mut h);
    for item in &turn.items {
        std::mem::discriminant(item).hash(&mut h);
        match item {
            TurnItem::UserText { text } | TurnItem::SystemNote { text } => {
                hash_str_edge(text, &mut h)
            }
            TurnItem::UserAttachments { attachments } => attachments.len().hash(&mut h),
            TurnItem::Thinking { text, ended_at, .. } => {
                ended_at.hash(&mut h);
                hash_str_edge(text, &mut h);
            }
            TurnItem::AssistantText { text, streaming } => {
                streaming.hash(&mut h);
                hash_str_edge(text, &mut h);
            }
            TurnItem::ToolCall {
                tool_name,
                call_id,
                status,
                args_stream,
                output_stream,
                ..
            } => {
                tool_name.hash(&mut h);
                call_id.hash(&mut h);
                (match status {
                    ToolCallStatus::Running => 0u8,
                    ToolCallStatus::Done => 1u8,
                    ToolCallStatus::Error => 2u8,
                })
                .hash(&mut h);
                args_stream.as_ref().map_or(0, String::len).hash(&mut h);
                output_stream.as_ref().map_or(0, String::len).hash(&mut h);
            }
            TurnItem::ToolOutput {
                call_id,
                text,
                is_error,
                diff,
                ..
            } => {
                call_id.hash(&mut h);
                is_error.hash(&mut h);
                text.len().hash(&mut h);
                diff.as_ref().map_or(0, String::len).hash(&mut h);
            }
            TurnItem::CompactionBanner {
                removed_messages,
                before_tokens,
                after_tokens,
                ..
            } => (removed_messages, before_tokens, after_tokens).hash(&mut h),
            TurnItem::SubagentMessage { child_id, text, .. } => {
                child_id.hash(&mut h);
                hash_str_edge(text, &mut h);
            }
            TurnItem::SubagentTool {
                call_id,
                done,
                is_error,
                ..
            } => (call_id, done, is_error).hash(&mut h),
            TurnItem::PlanDraft {
                draft_id,
                markdown,
                path,
            } => {
                draft_id.hash(&mut h);
                path.hash(&mut h);
                hash_str_edge(markdown, &mut h);
            }
            TurnItem::QuestionCard {
                call_id,
                status,
                answers,
                error_message,
                ..
            } => {
                call_id.hash(&mut h);
                std::mem::discriminant(status).hash(&mut h);
                answers.is_some().hash(&mut h);
                error_message.as_ref().map_or(0, String::len).hash(&mut h);
            }
            TurnItem::Error { code, message } => {
                code.hash(&mut h);
                hash_str_edge(message, &mut h);
            }
        }
    }
    if let Some(d) = deliverables {
        d.files.len().hash(&mut h);
        for f in &d.files {
            f.path.hash(&mut h);
            f.added_lines.hash(&mut h);
            f.deleted_lines.hash(&mut h);
        }
    }
    h.finish()
}

/// 零克隆原地同步回合派生缓存：仅对首次出现或内容指纹变化（如流式回合）执行分组归并。
pub(crate) fn sync_turn_cache(
    cache: &mut HashMap<String, CachedTurnData>,
    turns: &[Turn],
    workspace_changes: &[WorkspaceChangesEvent],
    turn_order: &mut Vec<String>,
) {
    turn_order.clear();
    turn_order.reserve(turns.len());
    // 修复原因/依据：预建 turn_id -> 最新 deliverables 索引，消除多轮长会话 O(T×C) 反复倒序全扫。
    let mut deliverables_by_turn: HashMap<String, &WorkspaceChangesEvent> =
        HashMap::with_capacity(workspace_changes.len());
    for ev in workspace_changes {
        deliverables_by_turn.insert(ev.turn_id.to_string(), ev);
    }
    for turn in turns {
        let deliverables = deliverables_by_turn.get(&turn.id).copied().or_else(|| {
            turn.rollout_id
                .as_deref()
                .and_then(|rid| deliverables_by_turn.get(rid).copied())
        });
        let fp = turn_fingerprint(turn, deliverables);
        turn_order.push(turn.id.clone());
        let cache_hit = cache.get(&turn.id).is_some_and(|c| c.fingerprint == fp);
        if cache_hit {
            continue;
        }
        cache.insert(
            turn.id.clone(),
            CachedTurnData {
                fingerprint: fp,
                turn_id: turn.id.clone(),
                is_streaming: turn.status == TurnRunStatus::Streaming,
                is_aborted: turn.status == TurnRunStatus::Aborted,
                complete_status: turn.complete_status,
                blocks: Arc::new(group_turn_items(turn)),
                changes: Arc::new(derive_turn_changes_with_deliverables(turn, deliverables)),
            },
        );
    }
    if turns.is_empty() && !cache.is_empty() {
        cache.clear();
    } else if cache.len() > turn_order.len().saturating_add(16) {
        let active: std::collections::HashSet<&str> =
            turn_order.iter().map(String::as_str).collect();
        cache.retain(|k, _| active.contains(k.as_str()));
    }
}

/// 格式化单轮错误标题文本（携带非空错误码前缀）。
pub(crate) fn format_turn_error_message(code: &str, message: &str) -> String {
    if code.is_empty() {
        message.to_string()
    } else {
        format!("[{code}] {message}")
    }
}

/// 渲染纯展示型消息流块（子代理注记、系统提示、错误卡、压缩徽标、计划草稿卡）。
///
/// 需要缓存 GPUI 实体或绑定状态回调的块（Markdown / Thinking / ActivityGroup / QuestionCard）
/// 由调用方 `MessageListView` 处理，此处统一返回 `None`。
pub(crate) fn render_passive_turn_block(
    block: &GroupedTurnBlock,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    match block {
        GroupedTurnBlock::SubagentNote { role, text, .. } => Some(
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .child(badge_pill(role.clone(), t.accent_bg, t.accent, t))
                .child(div().mt(px(4.0)).text_color(t.fg_2).child(text.clone()))
                .into_any_element(),
        ),
        GroupedTurnBlock::SystemNote { text } => Some(
            div()
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .bg(t.fill)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(text.clone())
                .into_any_element(),
        ),
        GroupedTurnBlock::Error { code, message } => Some(
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.danger_bg)
                .border_1()
                .border_color(t.danger.opacity(0.45))
                .text_size(px(t.fs_sm))
                .text_color(t.danger)
                .child(format_turn_error_message(code, message))
                .into_any_element(),
        ),
        GroupedTurnBlock::Compaction {
            removed_messages,
            before_tokens,
            after_tokens,
        } => Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .py(px(4.0))
                .child(badge_pill(
                    tr_vars(
                        "chat.compactedSummary",
                        &[
                            ("removed", removed_messages.to_string()),
                            ("before", before_tokens.to_string()),
                            ("after", after_tokens.to_string()),
                        ],
                        cx,
                    ),
                    t.fill,
                    t.fg_3,
                    t,
                ))
                .into_any_element(),
        ),
        GroupedTurnBlock::PlanDraft { markdown, .. } => Some(
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.accent_line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(tr_vars(
                    "chat.planDraftChars",
                    &[("count", markdown.chars().count().to_string())],
                    cx,
                ))
                .into_any_element(),
        ),
        GroupedTurnBlock::UserAttachments { .. }
        | GroupedTurnBlock::UserText { .. }
        | GroupedTurnBlock::Thinking { .. }
        | GroupedTurnBlock::ActivityGroup { .. }
        | GroupedTurnBlock::AssistantMarkdown { .. }
        | GroupedTurnBlock::QuestionCard { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::theme::ThemeState;

    #[test]
    fn error_message_prefixes_non_empty_code() {
        assert_eq!(format_turn_error_message("", "boom"), "boom");
        assert_eq!(
            format_turn_error_message("E_RATE", "limit"),
            "[E_RATE] limit"
        );
    }

    #[gpui_kit::test]
    fn passive_block_renderer_covers_all_status_variants(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let t = ThemeState::current(cx);
            let blocks = [
                GroupedTurnBlock::SubagentNote {
                    child_id: "sub-1".into(),
                    role: "reviewer".into(),
                    text: "done".into(),
                },
                GroupedTurnBlock::SystemNote {
                    text: "resumed".into(),
                },
                GroupedTurnBlock::Error {
                    code: "E1".into(),
                    message: "failed".into(),
                },
                GroupedTurnBlock::Compaction {
                    removed_messages: 4,
                    before_tokens: 1000,
                    after_tokens: 200,
                },
                GroupedTurnBlock::PlanDraft {
                    draft_id: "draft-1".into(),
                    markdown: "# plan".into(),
                },
            ];
            for b in &blocks {
                assert!(render_passive_turn_block(b, &t, cx).is_some());
            }
            assert!(
                render_passive_turn_block(
                    &GroupedTurnBlock::UserText { text: "hi".into() },
                    &t,
                    cx
                )
                .is_none()
            );
        });
    }
}
