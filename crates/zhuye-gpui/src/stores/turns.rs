//! Turn 与 TurnItem 纯变换辅助函数（对齐 `src/stores/agent/turns.ts`）。

use zhuye_desktop_host::services::agent::base64_encode;
use zhuye_protocol::event_msg::{ThinkingDeltaKind, TurnStatus};
use zhuye_protocol::{ContentBlock, ToolOutput, UserInputItem};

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

/// 确保目标 `id` 的 Turn 存在并返回其可变索引。
pub fn ensure_turn_idx(turns: &mut Vec<Turn>, id: &str) -> usize {
    if let Some(idx) = turns.iter().position(|t| t.id == id) {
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
    let ts = now_ms();
    if !matches!(item, TurnItem::Thinking { .. }) {
        close_open_thinking_items(&mut turns[idx].items, ts);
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
    let ts = now_ms();
    close_open_thinking_items(&mut turns[idx].items, ts);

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
    let Some(turn) = turns.iter_mut().find(|t| t.id == turn_id) else {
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
    let Some(turn) = turns.iter_mut().find(|t| t.id == turn_id) else {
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
            buf.push_str(delta);
            return;
        }
    }
}

/// 将工具输出流式预览增量追加到匹配 `call_id` 的进行中工具卡片。
pub fn append_tool_output_delta(turns: &mut [Turn], turn_id: &str, call_id: &str, delta: &str) {
    let Some(turn) = turns.iter_mut().find(|t| t.id == turn_id) else {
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
            buf.push_str(delta);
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
    let idx = ensure_turn_idx(turns, turn_id);
    let mut matched_tool = None;
    for item in turns[idx].items.iter_mut().rev() {
        if let TurnItem::ToolCall {
            call_id: cid,
            tool_name,
            args_summary,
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

    let summary = summarize_tool_output(output);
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
pub fn rewind_turns(turns: &mut Vec<Turn>, to_turn_id: Option<&str>) {
    let Some(target) = to_turn_id.filter(|s| !s.is_empty()) else {
        turns.pop();
        return;
    };
    if let Some(pos) = turns
        .iter()
        .position(|t| t.id == target || t.rollout_id.as_deref() == Some(target))
    {
        turns.truncate(pos);
    }
}

/// 生成工具调用参数的紧凑单行摘要，便于工具卡片标题展示。
pub fn summarize_args(args: &serde_json::Value, _tool_name: Option<&str>) -> String {
    match args {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => truncate_chars(s.trim(), 120),
        serde_json::Value::Object(map) => {
            for key in [
                "command",
                "cmd",
                "file_path",
                "path",
                "pattern",
                "query",
                "url",
                "target",
                "prompt",
                "task",
            ] {
                if let Some(val) = map.get(key).and_then(|v| v.as_str())
                    && !val.trim().is_empty()
                {
                    return truncate_chars(val.trim(), 120);
                }
            }
            let raw = serde_json::to_string(args).unwrap_or_default();
            truncate_chars(&raw, 120)
        }
        other => truncate_chars(&other.to_string(), 120),
    }
}

/// 从工具输出归纳文本正文、Unified Diff 及目标文件路径。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOutputSummary {
    pub text: String,
    pub diff: Option<String>,
    pub path: Option<String>,
}

/// 从强类型 [`ToolOutput`] 归纳摘要（同时抽取文本、Diff 与路径）。
pub fn summarize_tool_output(output: &ToolOutput) -> ToolOutputSummary {
    let mut texts = Vec::new();
    let mut diff = None;

    for block in &output.content {
        match block {
            ContentBlock::Text { text } => {
                if !text.is_empty() {
                    texts.push(text.clone());
                }
            }
            ContentBlock::Diff { unified_diff } => {
                if !unified_diff.trim().is_empty() {
                    diff = Some(unified_diff.clone());
                }
            }
            ContentBlock::Image { mime_type, .. } => {
                texts.push(format!("[image: {mime_type}]"));
            }
            ContentBlock::ToolUse { .. } | ContentBlock::ToolResult { .. } => {}
        }
    }

    let path = output
        .metadata
        .get("path")
        .or_else(|| output.metadata.get("file_path"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| diff.as_deref().and_then(extract_path_from_diff));

    ToolOutputSummary {
        text: texts.join("\n"),
        diff,
        path,
    }
}

/// 从 JSON 形态的 rollout `tool_result.output` 提取工具输出摘要。
pub fn summarize_tool_output_value(output: &serde_json::Value) -> ToolOutputSummary {
    if let Ok(typed) = serde_json::from_value::<ToolOutput>(output.clone()) {
        return summarize_tool_output(&typed);
    }
    let mut texts = Vec::new();
    let mut diff = None;
    if let Some(arr) = output.get("content").and_then(|v| v.as_array()) {
        for block in arr {
            match block.get("type").and_then(|t| t.as_str()) {
                Some("text") => {
                    if let Some(s) = block.get("text").and_then(|v| v.as_str())
                        && !s.is_empty()
                    {
                        texts.push(s.to_string());
                    }
                }
                Some("diff") => {
                    if let Some(d) = block.get("unified_diff").and_then(|v| v.as_str())
                        && !d.trim().is_empty()
                    {
                        diff = Some(d.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let path = output
        .get("metadata")
        .and_then(|m| m.get("path").or_else(|| m.get("file_path")))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| diff.as_deref().and_then(extract_path_from_diff));

    ToolOutputSummary {
        text: texts.join("\n"),
        diff,
        path,
    }
}

fn extract_path_from_diff(diff: &str) -> Option<String> {
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("+++ b/")
            && rest != "/dev/null"
        {
            return Some(rest.trim().to_string());
        }
        if let Some(rest) = line.strip_prefix("--- a/")
            && rest != "/dev/null"
        {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in s.char_indices().enumerate() {
        if count == max_chars {
            return format!("{}…", &s[..idx]);
        }
    }
    s.to_string()
}
