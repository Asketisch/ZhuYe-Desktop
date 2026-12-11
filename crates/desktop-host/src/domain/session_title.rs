//! 会话标题流式派生与标签净化纯领域模块（UI 无关、零 I/O）。
//!
//! 统一服务层 `services/sessions/titles` 与导入层 `domain/session_import` 对
//! Rollout JSONL 标题派生的语义：
//! - 先剥离 `<thinking>` 与 `<system-reminder>` 注入块，再执行 `derive_title` 截断；
//! - `TitleScanState` 按行流式消费 `&RolloutRecord`，支持首条有效 User 消息即提前终止扫描；
//! - 同时输出唯一会话 turn 计数，供原生 JSONL 导入复用而不触发二次解析。

use std::collections::HashSet;

use zhuye_protocol::{MessageRole, RolloutRecord, TurnId, derive_title};

/// 将多行文本空白折叠为单空格并按字符边界截断（超出时附加 `…`）。
pub fn collapse_and_truncate(raw: &str, max_chars: usize) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut iter = collapsed.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        Some(format!("{head}…"))
    } else {
        Some(head)
    }
}

/// 剥离成对 XML/伪标签块 `<open>...<close>`；遇到未闭合标签则裁剪至串尾。
pub fn strip_tagged_segment(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        match after.find(close) {
            Some(end) => {
                rest = &after[end + close.len()..];
            }
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// 剥离展示标题中的 `<system-reminder>` 注入片段并折叠空白（若整串仅为注入标签则保留原文 trim）。
pub fn strip_injection(title: &str) -> String {
    let out = strip_tagged_segment(title, "<system-reminder>", "</system-reminder>");
    let cleaned = out.trim();
    if cleaned.is_empty() {
        return title.trim().to_string();
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 早期未包裹 `<system-reminder>` 时落盘的内部 `/goal` 自动续跑文本常量与前缀。
const LEGACY_GOAL_DIRECT_WAKE: &str =
    "继续推进并执行当前目标（上一轮校验尚未达成目标，请基于事实状态继续完成改动与验证）。";
const LEGACY_GOAL_QUEUE_WAKE: &str = "继续推进当前目标(队列 goal 续跑)。";
const LEGACY_GOAL_CONTINUATION_PREFIX: &str =
    "[goal continuation] Continue working toward the active goal.";

/// 判断文本是否含有引擎内部 `/goal` 自动续跑标记（含带标签的新格式与未加标签的历史格式）。
pub fn contains_goal_continuation_marker(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed == LEGACY_GOAL_DIRECT_WAKE
        || trimmed == LEGACY_GOAL_QUEUE_WAKE
        || trimmed.starts_with(LEGACY_GOAL_CONTINUATION_PREFIX)
        || text.contains("[goal continuation] Continue working toward the active goal.")
        || text.contains(LEGACY_GOAL_DIRECT_WAKE)
        || text.contains(LEGACY_GOAL_QUEUE_WAKE)
}

/// 判断已剥离 `<system-reminder>` 的文本是否仅由历史未包裹的 `/goal` 自动续跑指令构成。
pub fn is_legacy_goal_continuation(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed == LEGACY_GOAL_DIRECT_WAKE
        || trimmed == LEGACY_GOAL_QUEUE_WAKE
        || trimmed.starts_with(LEGACY_GOAL_CONTINUATION_PREFIX)
}

/// 净化消息正文以派生标题：按需剥离 `<thinking>`、`<system-reminder>` 与历史 `/goal` 续跑文本，若仅剩空白则返回 `None`。
pub fn clean_message_text_for_title(raw: &str, strip_thinking: bool) -> Option<String> {
    let after_thinking = if strip_thinking {
        strip_tagged_segment(raw, "<thinking>", "</thinking>")
    } else {
        raw.to_string()
    };
    let cleaned = strip_tagged_segment(&after_thinking, "<system-reminder>", "</system-reminder>");
    let trimmed = cleaned.trim();
    (!trimmed.is_empty() && !is_legacy_goal_continuation(trimmed)).then(|| trimmed.to_string())
}

/// 从 `RolloutRecord::Message.content` 提取可读文本（兼容字符串与 `{type:"text"}` 内容块数组）。
///
/// 注：仅拼装 `"type": "text"` 块并以空格连接；非文本载荷返回 `None`，
/// 与 `session_import::helpers::extract_text_value` 的全量正文导入保持职责分离。
pub fn extract_rollout_message_text(content: &serde_json::Value) -> Option<String> {
    match content {
        serde_json::Value::String(s) if !s.trim().is_empty() && !is_legacy_goal_continuation(s) => {
            Some(s.clone())
        }
        serde_json::Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .filter(|t| !is_legacy_goal_continuation(t))
                .collect();
            let joined = texts.join(" ");
            (!joined.trim().is_empty()).then_some(joined)
        }
        _ => None,
    }
}

/// 从单条消息 `content` 派生净化后的会话标题（先剥标签再按 `derive_title` 截断）。
pub fn derive_rollout_message_title(
    content: &serde_json::Value,
    is_assistant: bool,
) -> Option<String> {
    let raw = extract_rollout_message_text(content)?;
    let cleaned = clean_message_text_for_title(&raw, is_assistant)?;
    derive_title(&cleaned)
}

/// 流式标题扫描状态机输出快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedTitleMeta {
    /// 扫描得到的元数据 `SessionMeta.session_id` 字符串（若存在）。
    pub session_id: Option<String>,
    /// 最终选定标题（优先级：首条 User > 首条 Assistant 回退 / Compaction 回退）。
    pub title: Option<String>,
    /// `title` 是否来自 User 首条有效消息（影响多轮转分片归并优先级）。
    pub is_user_title: bool,
    /// 文件是否包含有效对话轨迹（User / Assistant / Compaction），用于过滤空壳文件。
    pub has_conversation: bool,
    /// 统计到的去重 `TurnId` 数量（供原生 Rollout 导入填充会话轮次数）。
    pub turn_count: usize,
}

/// 零 I/O 流式会话标题累加器：逐条消费 `RolloutRecord` 并在捕获有效 User 标题后指示提前终止扫描。
#[derive(Debug, Default, Clone)]
pub struct TitleScanState {
    session_id: Option<String>,
    user_title: Option<String>,
    fallback_title: Option<String>,
    has_conversation: bool,
    unique_turns: HashSet<TurnId>,
}

impl TitleScanState {
    /// 创建一个空白的流式扫描累加器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入单条已反序列化的 `RolloutRecord`。
    pub fn push(&mut self, record: &RolloutRecord) {
        match record {
            RolloutRecord::SessionMeta { session_id, .. } => {
                self.session_id = Some(session_id.to_string());
            }
            RolloutRecord::Message {
                turn_id,
                role,
                content,
            } => {
                self.unique_turns.insert(*turn_id);
                match role {
                    MessageRole::User => {
                        self.has_conversation = true;
                        if self.user_title.is_none() {
                            self.user_title = derive_rollout_message_title(content, false);
                        }
                    }
                    MessageRole::Assistant => {
                        self.has_conversation = true;
                        if self.fallback_title.is_none() {
                            self.fallback_title = derive_rollout_message_title(content, true);
                        }
                    }
                    _ => {}
                }
            }
            RolloutRecord::Compaction { summary, .. } => {
                self.has_conversation = true;
                if self.fallback_title.is_none()
                    && let Some(cleaned) = clean_message_text_for_title(summary, false)
                {
                    self.fallback_title = derive_title(&cleaned);
                }
            }
            _ => {}
        }
    }

    /// 是否已经取得最高优先级的 User 首条标题，允许流式扫描立即 `break` 停止读取后续行。
    pub fn is_ready_to_stop(&self) -> bool {
        self.user_title.is_some()
    }

    /// 结束扫描并生成紧凑元数据快照。
    pub fn finish(self) -> DerivedTitleMeta {
        let is_user_title = self.user_title.is_some();
        let title = self.user_title.or(self.fallback_title);
        DerivedTitleMeta {
            session_id: self.session_id,
            title,
            is_user_title,
            has_conversation: self.has_conversation,
            turn_count: self.unique_turns.len(),
        }
    }
}
