//! 遗留会话回滚提取：当历史会话缺少独立 `_goals` 侧车文件时，从既有 rollout 记录识别未完成目标。

use chrono::{DateTime, Utc};
use zhuye_protocol::{GoalState, MessageRole, RolloutRecord, TurnId};

use super::session_title::{contains_goal_continuation_marker, strip_injection};

/// 从会话历史 `RolloutRecord` 切片提取最近一次活跃过的可恢复目标状态（用于旧版会话回退）。
///
/// 匹配优先级：
/// 1. 引擎续跑注入的 `<system-reminder>[goal continuation]...<objective>...</objective>` 块（如已开启多轮的旧会话）；
/// 2. 用户显式发送的 `/goal <目标描述>` 指令。
///
/// 返回的 [`GoalState`] 状态统一标为 [`zhuye_protocol::GoalStatus::Paused`]，供宿主与前端展示“恢复目标”。
pub fn extract_legacy_goal_from_records(records: &[RolloutRecord]) -> Option<GoalState> {
    let mut latest_goal: Option<String> = None;
    let mut latest_goal_turn_pos: Option<usize> = None;
    let mut continuation_turn_ids: Vec<TurnId> = Vec::new();
    let mut started_at: Option<DateTime<Utc>> = None;
    let mut total_tokens_used: u64 = 0;

    for (idx, record) in records.iter().enumerate() {
        match record {
            RolloutRecord::SessionMeta { started_at: ts, .. } => {
                if started_at.is_none() {
                    started_at = Some(*ts);
                }
            }
            RolloutRecord::Message {
                turn_id,
                role: MessageRole::User,
                content,
            } => {
                let raw = raw_text_from_content(content);
                if raw.trim().is_empty() {
                    continue;
                }
                if contains_goal_continuation_marker(&raw)
                    || (raw.contains("[goal continuation]") && raw.contains("<objective>"))
                {
                    if let Some(obj) = extract_xml_tag(&raw, "<objective>", "</objective>") {
                        if latest_goal.as_deref() != Some(obj.as_str()) {
                            latest_goal = Some(obj);
                            latest_goal_turn_pos = Some(idx);
                            continuation_turn_ids.clear();
                        }
                        if !continuation_turn_ids.contains(turn_id) {
                            continuation_turn_ids.push(*turn_id);
                        }
                    }
                    continue;
                }
                let cleaned = strip_injection(&raw);
                if let Some(obj) = extract_slash_goal_arg(&cleaned) {
                    latest_goal = Some(obj);
                    latest_goal_turn_pos = Some(idx);
                    continuation_turn_ids.clear();
                }
            }
            RolloutRecord::TokenCount { usage, .. } => {
                if latest_goal_turn_pos.is_some() {
                    total_tokens_used =
                        total_tokens_used.saturating_add(u64::from(usage.total_tokens));
                }
            }
            _ => {}
        }
    }

    let goal = latest_goal?;
    let mut state = GoalState::new(goal, None, None);
    state.status = zhuye_protocol::GoalStatus::Paused;
    // 若仅见到续跑注入（例如最早的 `/goal` 首轮已被旧版轮转删掉），至少已执行过续跑轮次；
    // 给一个不夸大的已执行轮次下界（见到的续跑 turn 数 + 1），便于用户感知此前已有推进进度。
    let seen_turns = u32::try_from(continuation_turn_ids.len()).unwrap_or(u32::MAX);
    state.turn_count = if continuation_turn_ids.is_empty() {
        1
    } else {
        seen_turns.saturating_add(1)
    };
    state.tokens_used = total_tokens_used;
    if let Some(ts) = started_at {
        state.started_at = ts;
    }
    Some(state)
}

fn raw_text_from_content(content: &serde_json::Value) -> String {
    match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
            .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn extract_xml_tag(raw: &str, open_tag: &str, close_tag: &str) -> Option<String> {
    let start = raw.find(open_tag)? + open_tag.len();
    let rest = &raw[start..];
    let end = rest.find(close_tag)?;
    let inner = rest[..end].trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

fn extract_slash_goal_arg(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix("/goal")?;
    if !rest.is_empty() && !rest.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    let arg = rest.trim();
    (!arg.is_empty()).then(|| arg.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::{ThreadId, TokenUsage};

    #[test]
    fn extracts_objective_from_rotated_goal_continuation_records() {
        let sid = ThreadId::new();
        let t5 = TurnId::new();
        let t6 = TurnId::new();
        let t7 = TurnId::new();
        let records = vec![
            RolloutRecord::session_meta(sid, "minimax/DeepSeek-Flash"),
            RolloutRecord::message(
                t5,
                MessageRole::Assistant,
                serde_json::json!("早期轮转截断后从 Turn 5 半途开始"),
            ),
            RolloutRecord::message(
                t6,
                MessageRole::User,
                serde_json::json!(
                    "<system-reminder>[goal continuation] Continue working toward the active goal.\n\n<objective>仔细阅读 @docs 目录的文档，检查 bug 并推进</objective></system-reminder>"
                ),
            ),
            RolloutRecord::TokenCount {
                turn_id: t6,
                usage: TokenUsage {
                    input_tokens: 1000,
                    output_tokens: 200,
                    total_tokens: 1200,
                    ..Default::default()
                },
                cost_usd: None,
                model: None,
                provider: None,
                at: Utc::now(),
            },
            RolloutRecord::message(
                t7,
                MessageRole::User,
                serde_json::json!("继续"),
            ),
        ];

        let state = extract_legacy_goal_from_records(&records).expect("应提取出遗留目标");
        assert_eq!(state.goal, "仔细阅读 @docs 目录的文档，检查 bug 并推进");
        assert_eq!(state.status, zhuye_protocol::GoalStatus::Paused);
        assert_eq!(state.turn_count, 2);
        assert_eq!(state.tokens_used, 1200);
    }

    #[test]
    fn extracts_goal_from_slash_command_when_no_continuation_exists() {
        let records = vec![RolloutRecord::message(
            TurnId::new(),
            MessageRole::User,
            serde_json::json!("/goal 补全所有单元测试"),
        )];
        let state = extract_legacy_goal_from_records(&records).expect("应识别 /goal 首条输入");
        assert_eq!(state.goal, "补全所有单元测试");
        assert_eq!(state.turn_count, 1);
    }
}
