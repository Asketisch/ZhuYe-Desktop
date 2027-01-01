//! Turn 与 TurnItem 纯变换辅助函数（对齐 `src/stores/agent/turns.ts`）。

pub mod turns_question;
pub mod turns_summary;

use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::event_msg::{ThinkingDeltaKind, TurnStatus};
use zhuye_protocol::{ToolOutput, UserInputItem};

use crate::stores::types::{
    TokenSnapshot, ToolCallStatus, Turn, TurnItem, TurnRunStatus, UserAttachmentMeta, now_ms,
};

/// 将用户提交的 `UserInputItem` 切片转换为气泡顶部附件胶囊元数据。
///
/// 跳过注入的图片来源标注文本；将内联字节编码为轻量化 data URL。
pub fn user_attachments_from_items(items: &[UserInputItem]) -> Vec<UserAttachmentMeta> {
    let mut result = Vec::new();
    let mut pending_source: Option<String> = None;

    for item in items {
        match item {
            UserInputItem::File { path, range } => {
                pending_source = None;
                result.push(UserAttachmentMeta::File {
                    path: path.clone(),
                    range: range.clone(),
                });
            }
            UserInputItem::Skill { name, .. } => {
                pending_source = None;
                result.push(UserAttachmentMeta::Skill { name: name.clone() });
            }
            UserInputItem::Image { data, mime_type } => {
                let encoded = base64_encode(data);
                result.push(UserAttachmentMeta::Image {
                    src: format!("data:{mime_type};base64,{encoded}"),
                    mime: mime_type.clone(),
                    source: pending_source.take(),
                });
            }
            UserInputItem::Text { text } => {
                if crate::stores::policy::is_image_marker_text(text) {
                    pending_source = Some(text.trim().to_string());
                } else {
                    pending_source = None;
                }
            }
            UserInputItem::LocalImage { .. } | UserInputItem::QuestionAnswer { .. } => {}
        }
    }
    result
}

/// 关闭指定 Turn 末尾所有尚未结束时间戳的思考片段。
pub fn close_open_thinking_items(items: &mut [TurnItem], ts: u64) {
    for item in items.iter_mut() {
        if let TurnItem::Thinking {
            started_at,
            ended_at,
            ..
        } = item
            && ended_at.is_none()
        {
            if started_at.is_none() {
                *started_at = Some(ts);
            }
            *ended_at = Some(ts);
        }
    }
}

/// 工具实时参数/输出预览缓冲区硬上限（256 KiB），超限时保留尾部 192 KiB 防 O(N^2) 渲染拖慢。
const MAX_TOOL_PREVIEW_BYTES: usize = 256 * 1024;
const KEEP_TOOL_PREVIEW_TAIL_BYTES: usize = 192 * 1024;

fn append_bounded_preview(buf: &mut String, delta: &str) {
    buf.push_str(delta);
    if buf.len() > MAX_TOOL_PREVIEW_BYTES {
        let mut cut = buf.len() - KEEP_TOOL_PREVIEW_TAIL_BYTES;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

/// 逆序查找目标 Turn（活跃流式 Turn 总在队尾，快路径 O(1)）。
fn find_turn_mut_rev<'a>(turns: &'a mut [Turn], id: &str) -> Option<&'a mut Turn> {
    if turns.last().is_some_and(|t| t.id == id) {
        return turns.last_mut();
    }
    turns.iter_mut().rev().find(|t| t.id == id)
}

/// 确保目标 `id` 的 Turn 存在并返回其可变索引（逆序定位 O(1)）。
pub fn ensure_turn_idx(turns: &mut Vec<Turn>, id: &str) -> usize {
    if !turns.is_empty() && turns[turns.len() - 1].id == id {
        return turns.len() - 1;
    }
    if let Some(idx) = turns.iter().rposition(|t| t.id == id) {
        return idx;
    }
    turns.push(Turn {
        id: id.to_string(),
        rollout_id: None,
        items: Vec::new(),
        status: TurnRunStatus::Streaming,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    });
    turns.len() - 1
}

/// 向指定 Turn 追加一条独立条目，同时关闭前序未闭合的思考块计时。
pub fn append_item(turns: &mut Vec<Turn>, turn_id: &str, item: TurnItem) {
    let idx = ensure_turn_idx(turns, turn_id);
    if !matches!(item, TurnItem::Thinking { .. })
        && matches!(
            turns[idx].items.last(),
            Some(TurnItem::Thinking { ended_at: None, .. })
        )
    {
        close_open_thinking_items(&mut turns[idx].items, now_ms());
    }
    turns[idx].items.push(item);
}

/// 将思考增量追加或拼接到同一变体（`Raw` / `Summary`）的当前思考块。
pub fn append_thinking_delta(
    turns: &mut Vec<Turn>,
    turn_id: &str,
    delta: &str,
    variant: ThinkingDeltaKind,
) {
    let idx = ensure_turn_idx(turns, turn_id);
    let ts = now_ms();
    let items = &mut turns[idx].items;

    if let Some(TurnItem::Thinking {
        text,
        variant: prev_variant,
        started_at,
        ended_at,
    }) = items.last_mut()
    {
        if *prev_variant == variant {
            if started_at.is_none() {
                *started_at = Some(ts);
            }
            *ended_at = None;
            text.push_str(delta);
            return;
        }
        // 变体切换（如 Raw → Summary）时闭合前一块再起新块。
        *ended_at = Some(ts);
    }

    items.push(TurnItem::Thinking {
        text: delta.to_string(),
        variant,
        started_at: Some(ts),
        ended_at: None,
    });
}

/// 追加或续写流式助手文本（`agent_message_delta` 路径）。
pub fn append_assistant_delta(turns: &mut Vec<Turn>, turn_id: &str, delta: &str) {
    let idx = ensure_turn_idx(turns, turn_id);
    if matches!(
        turns[idx].items.last(),
        Some(TurnItem::Thinking { ended_at: None, .. })
    ) {
        close_open_thinking_items(&mut turns[idx].items, now_ms());
    }

    if let Some(TurnItem::AssistantText { text, streaming }) = turns[idx].items.last_mut()
        && *streaming
    {
        text.push_str(delta);
        return;
    }

    turns[idx].items.push(TurnItem::AssistantText {
        text: delta.to_string(),
        streaming: true,
    });
}

/// 重置本 Turn 正在流式生成的助手缓冲（`agent_message_reset`：保留已完成工具结果）。
pub fn reset_assistant_streaming_item(turns: &mut [Turn], turn_id: &str) {
    let Some(turn) = find_turn_mut_rev(turns, turn_id) else {
        return;
    };
    let ts = now_ms();
    close_open_thinking_items(&mut turn.items, ts);
    turn.items.retain(|item| match item {
        TurnItem::AssistantText { streaming, .. } => !streaming,
        TurnItem::ToolCall { status, .. } => *status != ToolCallStatus::Running,
        _ => true,
    });
}

/// 落地非流式或终态完整助手消息；若末尾已有流式块则更新文本并收口为非流式。
pub fn finalize_assistant_text(turns: &mut Vec<Turn>, turn_id: &str, full_text: &str) {
    let idx = ensure_turn_idx(turns, turn_id);
    let ts = now_ms();
    close_open_thinking_items(&mut turns[idx].items, ts);

    if let Some(TurnItem::AssistantText { text, streaming }) = turns[idx].items.last_mut()
        && *streaming
    {
        if !full_text.is_empty() {
            *text = full_text.to_string();
        }
        *streaming = false;
        return;
    }

    turns[idx].items.push(TurnItem::AssistantText {
        text: full_text.to_string(),
        streaming: false,
    });
}

/// 将工具参数增量追加到匹配 `call_id` 的进行中工具卡片。
pub fn append_tool_args_delta(turns: &mut [Turn], turn_id: &str, call_id: &str, delta: &str) {
    let Some(turn) = find_turn_mut_rev(turns, turn_id) else {
        return;
    };
    for item in turn.items.iter_mut().rev() {
        if let TurnItem::ToolCall {
            call_id: cid,
            args_stream,
            ..
        } = item
            && cid == call_id
        {
            let buf = args_stream.get_or_insert_with(String::new);
            append_bounded_preview(buf, delta);
            return;
        }
    }
}

/// 将工具输出流式预览增量追加到匹配 `call_id` 的进行中工具卡片（逆序定位 + 有界截断）。
pub fn append_tool_output_delta(turns: &mut [Turn], turn_id: &str, call_id: &str, delta: &str) {
    let Some(turn) = find_turn_mut_rev(turns, turn_id) else {
        return;
    };
    for item in turn.items.iter_mut().rev() {
        if let TurnItem::ToolCall {
            call_id: cid,
            output_stream,
            ..
        } = item
            && cid == call_id
        {
            let buf = output_stream.get_or_insert_with(String::new);
            append_bounded_preview(buf, delta);
            return;
        }
    }
}

/// 工具调用收尾：更新匹配 `ToolCall` 状态（必要时回填最终 `args`），并追加 `ToolOutput`。
#[allow(clippy::too_many_arguments)]
pub fn complete_tool(
    turns: &mut Vec<Turn>,
    turn_id: &str,
    call_id: &str,
    is_error: bool,
    output: &ToolOutput,
    final_args: Option<&serde_json::Value>,
    child_id: Option<String>,
) -> Option<String> {
    let idx = find_turn_with_call(turns, turn_id, call_id)
        .unwrap_or_else(|| ensure_turn_idx(turns, turn_id));
    let mut matched_tool = None;
    for item in turns[idx].items.iter_mut().rev() {
        if let TurnItem::ToolCall {
            call_id: cid,
            tool_name,
            args_summary,
            args_stream,
            output_stream,
            status,
            ..
        } = item
            && cid == call_id
        {
            *status = if is_error {
                ToolCallStatus::Error
            } else {
                ToolCallStatus::Done
            };
            // 工具终态后已生成最终摘要与 ToolOutput，立即释放流式增量缓冲避免深拷贝放大内存。
            *args_stream = None;
            *output_stream = None;
            if let Some(args) = final_args
                && !args.is_null()
            {
                let refreshed = summarize_args(args, Some(tool_name));
                if !refreshed.is_empty() {
                    *args_summary = refreshed;
                }
            }
            matched_tool = Some(tool_name.clone());
            break;
        }
    }

    let mut summary = summarize_tool_output(output);
    // 密钥提问的答案只回给模型；界面工具输出不回显明文。
    if matched_tool.as_deref() == Some("ask_user")
        && final_args
            .and_then(|args| args.get("secret"))
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    {
        summary.text = "[REDACTED]".into();
        summary.diff = None;
    }
    if !summary.text.is_empty() || summary.diff.is_some() || is_error {
        turns[idx].items.push(TurnItem::ToolOutput {
            call_id: call_id.to_string(),
            text: summary.text,
            diff: summary.diff,
            path: summary.path,
            is_error,
            child_id,
            elapsed_ms: Some(output.elapsed_ms),
        });
    }
    matched_tool
}

/// 将指定 Turn 标记为终态，闭合思考块、流式文本与未完成工具调用。
pub fn mark_turn(
    turns: &mut [Turn],
    turn_id: &str,
    status: TurnRunStatus,
    tokens: Option<TokenSnapshot>,
    complete_status: Option<TurnStatus>,
) {
    let Some(turn) = turns.iter_mut().find(|t| t.id == turn_id) else {
        return;
    };
    let ts = now_ms();
    close_open_thinking_items(&mut turn.items, ts);
    for item in turn.items.iter_mut() {
        match item {
            TurnItem::AssistantText { streaming, .. } => *streaming = false,
            TurnItem::ToolCall {
                status: call_status,
                ..
            } if *call_status == ToolCallStatus::Running => {
                *call_status = if status == TurnRunStatus::Aborted {
                    ToolCallStatus::Error
                } else {
                    ToolCallStatus::Done
                };
            }
            _ => {}
        }
    }
    crate::stores::turns_question::close_pending_question_cards(
        &mut turn.items,
        crate::stores::aux_types::QuestionCardStatus::Cancelled,
    );
    turn.status = status;
    if tokens.is_some() {
        turn.tokens = tokens;
    }
    if complete_status.is_some() {
        turn.complete_status = complete_status;
    }
    turn.completed_at = Some(ts);
}

/// 中止指定 Turn；当空闲期中断携带新 `turn_id` 且找不到对应条目时，回落到最后一条 `Streaming` Turn。
pub fn abort_turn_or_latest_streaming(turns: &mut [Turn], turn_id: &str) {
    if turns.iter().any(|t| t.id == turn_id) {
        mark_turn(turns, turn_id, TurnRunStatus::Aborted, None, None);
        return;
    }
    if let Some(target_id) = turns
        .iter()
        .rev()
        .find(|t| t.status == TurnRunStatus::Streaming)
        .map(|t| t.id.clone())
    {
        mark_turn(turns, &target_id, TurnRunStatus::Aborted, None, None);
    }
}

/// 回退 Turn 列表到 `to_turn_id` 之前（按 `id` 或 `rollout_id` 匹配；`None` 丢弃末尾一轮）。
/// 返回是否实际移除了至少一轮（用于避免乐观回退后迟到的 `TurnRewound` 误清后续新建回合状态）。
pub fn rewind_turns(turns: &mut Vec<Turn>, to_turn_id: Option<&str>) -> bool {
    let Some(target) = to_turn_id.filter(|s| !s.is_empty()) else {
        return turns.pop().is_some();
    };
    if let Some(pos) = turns
        .iter()
        .position(|t| t.id == target || t.rollout_id.as_deref() == Some(target))
    {
        turns.truncate(pos);
        return true;
    }
    false
}

pub use crate::stores::turns_summary::{
    ToolOutputSummary, summarize_args, summarize_tool_output, summarize_tool_output_value,
};

fn find_turn_with_call(turns: &[Turn], turn_id: &str, call_id: &str) -> Option<usize> {
    let has_call = |t: &Turn| {
        t.items.iter().any(|it| {
            matches!(
                it,
                TurnItem::ToolCall { call_id: cid, .. }
                    | TurnItem::QuestionCard { call_id: cid, .. }
                    if cid == call_id
            )
        })
    };
    turns
        .iter()
        .rposition(|t| t.id == turn_id && has_call(t))
        .or_else(|| turns.iter().rposition(has_call))
}
