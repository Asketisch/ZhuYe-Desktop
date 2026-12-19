//! 活跃会话在途 Turn 内存预览缓冲（供移动端中途接入时立即可见流式输出与工具调用）。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use zhuye_protocol::{Event, EventMsg, Op, ThreadId, UserInputItem};

/// 单个文本字段的预览字节上限（避免长会话占用多余内存）。
const MAX_PREVIEW_BYTES: usize = 64 * 1024;
/// 最多保留多少条在途工具预览。
const MAX_TOOL_PREVIEWS: usize = 24;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ToolCallPreview {
    pub call_id: String,
    pub tool_name: String,
    pub done: bool,
    pub is_error: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct InFlightTurnPreview {
    pub user_text: String,
    pub thinking_text: String,
    pub assistant_text: String,
    pub tool_calls: Vec<ToolCallPreview>,
}

fn append_capped(dst: &mut String, delta: &str) {
    if delta.is_empty() || dst.len() >= MAX_PREVIEW_BYTES {
        return;
    }
    let remain = MAX_PREVIEW_BYTES - dst.len();
    if delta.len() <= remain {
        dst.push_str(delta);
    } else {
        let mut end = remain;
        while end > 0 && !delta.is_char_boundary(end) {
            end -= 1;
        }
        dst.push_str(&delta[..end]);
    }
}

/// 从 `Op::UserInput` / `Op::Steer` 提取纯文本预览（供桌面气泡同步与在途预览）。
pub(crate) fn extract_op_user_text(op: &Op) -> Option<String> {
    let items = match op {
        Op::UserInput { items, .. } | Op::Steer { items, .. } => items,
        _ => return None,
    };
    let mut parts = Vec::new();
    for item in items {
        if let UserInputItem::Text { text } = item
            && !text.trim().is_empty()
        {
            parts.push(text.trim().to_string());
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// 按事件更新指定会话的在途预览缓冲。
pub(crate) fn observe_preview_event(
    map: &mut HashMap<ThreadId, InFlightTurnPreview>,
    sid: ThreadId,
    event: &Event,
) {
    match &event.msg {
        EventMsg::TurnStarted(_) => {
            let slot = map.entry(sid).or_default();
            slot.thinking_text.clear();
            slot.assistant_text.clear();
            slot.tool_calls.clear();
        }
        EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_) | EventMsg::ShutdownComplete => {
            map.remove(&sid);
        }
        EventMsg::AgentMessageReset(_) => {
            if let Some(slot) = map.get_mut(&sid) {
                slot.thinking_text.clear();
                slot.assistant_text.clear();
            }
        }
        EventMsg::ThinkingDelta(ev) => {
            append_capped(&mut map.entry(sid).or_default().thinking_text, &ev.delta);
        }
        EventMsg::AgentMessageDelta(ev) => {
            append_capped(&mut map.entry(sid).or_default().assistant_text, &ev.delta);
        }
        EventMsg::AgentMessage(ev) => {
            let slot = map.entry(sid).or_default();
            slot.assistant_text.clear();
            append_capped(&mut slot.assistant_text, &ev.text);
        }
        EventMsg::ToolCallBegin(ev) => {
            let slot = map.entry(sid).or_default();
            if slot.tool_calls.len() < MAX_TOOL_PREVIEWS {
                slot.tool_calls.push(ToolCallPreview {
                    call_id: ev.call_id.clone(),
                    tool_name: ev.tool_name.clone(),
                    done: false,
                    is_error: false,
                });
            }
        }
        EventMsg::ToolCallEnd(ev) => {
            if let Some(slot) = map.get_mut(&sid)
                && let Some(tc) = slot.tool_calls.iter_mut().find(|t| t.call_id == ev.call_id)
            {
                tc.done = true;
                tc.is_error = ev.is_error;
            }
        }
        EventMsg::Custom(ev) if ev.kind == "zhuye.remote_user_input" => {
            if let Some(text) = ev.payload.get("text").and_then(|v| v.as_str()) {
                let slot = map.entry(sid).or_default();
                slot.user_text.clear();
                append_capped(&mut slot.user_text, text);
            }
        }
        _ => {}
    }
}
