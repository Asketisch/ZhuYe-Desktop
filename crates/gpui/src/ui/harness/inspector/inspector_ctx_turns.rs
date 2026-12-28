//! 从会话 Turns 时间线抽出文件读取、工具输出、技能挂载与对话轮次 token 估算。

use std::collections::BTreeMap;

use super::inspector_ctx_data::{CtxItem, estimate_tokens};
use crate::stores::types::{AgentState, ToolCallStatus, TurnItem, UserAttachmentMeta};

pub(super) struct ExtractedTurns {
    pub files: Vec<CtxItem>,
    pub results: Vec<CtxItem>,
    pub chat: Vec<CtxItem>,
    pub skills: Vec<CtxItem>,
    pub used_tools: Vec<String>,
}

pub(super) fn extract_turn_parts(state: &AgentState) -> ExtractedTurns {
    let mut files_acc: BTreeMap<(&'static str, String), CtxItem> = BTreeMap::new();
    let mut results_acc: BTreeMap<String, CtxItem> = BTreeMap::new();
    let mut skills_acc: BTreeMap<(&'static str, String), CtxItem> = BTreeMap::new();
    let mut chat_items: Vec<CtxItem> = Vec::new();
    let mut used_tools: Vec<String> = Vec::new();
    let mut call_meta: BTreeMap<String, (String, String)> = BTreeMap::new();

    for (turn_idx, turn) in state.turns().iter().enumerate() {
        let mut turn_chat_toks = 0u32;
        for item in &turn.items {
            match item {
                TurnItem::UserText { text }
                | TurnItem::AssistantText { text, .. }
                | TurnItem::Thinking { text, .. }
                | TurnItem::SystemNote { text } => {
                    turn_chat_toks = turn_chat_toks.saturating_add(estimate_tokens(text));
                }
                TurnItem::PlanDraft { markdown, .. } => {
                    turn_chat_toks = turn_chat_toks.saturating_add(estimate_tokens(markdown));
                }
                TurnItem::QuestionCard {
                    questions,
                    answers,
                    error_message,
                    ..
                } => {
                    let q_toks: u32 = questions
                        .iter()
                        .map(|q| estimate_tokens(&q.question).saturating_add(16))
                        .sum();
                    let a_toks: u32 = answers
                        .as_ref()
                        .map(|a| {
                            a.answers
                                .iter()
                                .filter_map(|item| item.custom.as_deref())
                                .map(estimate_tokens)
                                .sum()
                        })
                        .unwrap_or(0);
                    let e_toks = error_message.as_deref().map_or(0, estimate_tokens);
                    turn_chat_toks = turn_chat_toks.saturating_add(
                        q_toks.saturating_add(a_toks).saturating_add(e_toks).max(16),
                    );
                }
                TurnItem::Error { message, .. } => {
                    turn_chat_toks = turn_chat_toks.saturating_add(estimate_tokens(message));
                }
                TurnItem::UserAttachments { attachments } => {
                    for att in attachments {
                        match att {
                            UserAttachmentMeta::File { path, .. } => {
                                upsert_item(&mut files_acc, "read", path, 180)
                            }
                            UserAttachmentMeta::Image { source, .. } => {
                                upsert_item(
                                    &mut files_acc,
                                    "image",
                                    source.as_deref().unwrap_or("image"),
                                    800,
                                );
                            }
                            UserAttachmentMeta::Skill { name } => {
                                upsert_item(&mut skills_acc, "skills", name, 240)
                            }
                        }
                    }
                }
                TurnItem::ToolCall {
                    tool_name,
                    args_summary,
                    call_id,
                    status,
                    output_stream,
                    ..
                } => {
                    let norm = tool_name.to_ascii_lowercase();
                    if !used_tools.contains(&norm) {
                        used_tools.push(norm.clone());
                    }
                    call_meta.insert(call_id.clone(), (norm.clone(), args_summary.clone()));
                    turn_chat_toks =
                        turn_chat_toks.saturating_add(estimate_tokens(args_summary).max(16));
                    if *status == ToolCallStatus::Running
                        && let Some(out) = output_stream.as_deref().filter(|s| !s.is_empty())
                    {
                        record_tool_result(
                            &mut files_acc,
                            &mut results_acc,
                            &norm,
                            args_summary,
                            None,
                            estimate_tokens(out),
                        );
                    }
                }
                TurnItem::ToolOutput {
                    call_id,
                    text,
                    diff,
                    path,
                    ..
                } => {
                    let (tool_name, args_summary) = call_meta
                        .get(call_id)
                        .cloned()
                        .unwrap_or_else(|| ("tool".to_string(), String::new()));
                    let toks = estimate_tokens(text)
                        .saturating_add(diff.as_deref().map_or(0, estimate_tokens))
                        .max(16);
                    record_tool_result(
                        &mut files_acc,
                        &mut results_acc,
                        &tool_name,
                        &args_summary,
                        path.as_deref(),
                        toks,
                    );
                }
                TurnItem::CompactionBanner { after_tokens, .. } if *after_tokens > 0 => {
                    chat_items.push(CtxItem::single("compacted", "compacted", *after_tokens));
                }
                TurnItem::CompactionBanner { .. }
                | TurnItem::SubagentMessage { .. }
                | TurnItem::SubagentTool { .. } => {
                    // 子代理拥有独立上下文窗口，不计入主 Agent 上下文构成统计。
                }
            }
        }
        if turn_chat_toks > 0 {
            chat_items.push(CtxItem::single(
                (turn_idx + 1).to_string(),
                "turn",
                turn_chat_toks,
            ));
        }
    }

    ExtractedTurns {
        files: files_acc.into_values().collect(),
        results: results_acc.into_values().collect(),
        chat: chat_items,
        skills: skills_acc.into_values().collect(),
        used_tools,
    }
}

fn upsert_item(
    acc: &mut BTreeMap<(&'static str, String), CtxItem>,
    tag: &'static str,
    name: &str,
    tokens: u32,
) {
    let it = acc
        .entry((tag, name.to_string()))
        .or_insert_with(|| CtxItem {
            name: name.to_string(),
            tag,
            count: 0,
            tokens: 0,
        });
    it.count += 1;
    it.tokens = it.tokens.saturating_add(tokens);
}

fn record_tool_result(
    files_acc: &mut BTreeMap<(&'static str, String), CtxItem>,
    results_acc: &mut BTreeMap<String, CtxItem>,
    tool_name: &str,
    args_summary: &str,
    output_path: Option<&str>,
    tokens: u32,
) {
    if matches!(
        tool_name,
        "read" | "read_file" | "view_file" | "image_view" | "notebook_read"
    ) {
        let target = output_path
            .filter(|s| !s.is_empty())
            .or_else(|| (!args_summary.is_empty()).then_some(args_summary));
        if let Some(path) = target {
            upsert_item(
                files_acc,
                if tool_name == "image_view" {
                    "image"
                } else {
                    "read"
                },
                path,
                tokens,
            );
            return;
        }
    }
    if matches!(tool_name, "bash" | "shell" | "exec") {
        let paths = extract_read_files_from_cmd(args_summary);
        if !paths.is_empty() {
            let each = (tokens / paths.len() as u32).max(1);
            for (i, f) in paths.iter().enumerate() {
                let extra = if i == 0 {
                    tokens.saturating_sub(each * paths.len() as u32)
                } else {
                    0
                };
                upsert_item(files_acc, "shell", f, each.saturating_add(extra));
            }
            return;
        }
    }
    let display = if tool_name.is_empty() {
        "tool"
    } else {
        tool_name
    }
    .to_string();
    let entry = results_acc
        .entry(display.clone())
        .or_insert_with(|| CtxItem {
            name: display,
            tag: "result",
            count: 0,
            tokens: 0,
        });
    entry.count += 1;
    entry.tokens = entry.tokens.saturating_add(tokens);
}

fn extract_read_files_from_cmd(cmd: &str) -> Vec<String> {
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let head = parts[0].rsplit('/').next().unwrap_or(parts[0]);
    if !matches!(head, "cat" | "head" | "tail" | "nl" | "bat") {
        return Vec::new();
    }
    parts[1..]
        .iter()
        .filter(|tok| !tok.starts_with('-') && !tok.contains(['|', '>', ';', '&']))
        .map(|tok| tok.trim_matches(['"', '\'']).to_string())
        .filter(|s| !s.is_empty())
        .take(4)
        .collect()
}

pub(super) fn distribute_tool_schemas(total: u32, used_tools: &[String]) -> Vec<CtxItem> {
    const BUILTINS: &[&str] = &[
        "bash",
        "read",
        "edit",
        "write",
        "grep",
        "glob",
        "ast",
        "webfetch",
        "websearch",
        "ask_user_question",
        "ask_user",
        "request_human_input",
        "plan_write",
        "enter_plan_mode",
        "exit_plan_mode",
        "enter_worktree",
        "exit_worktree",
        "tool_search",
        "image_view",
        "notebook_edit",
        "background_status",
        "brief",
        "get_context_remaining",
        "checkpoint",
        "rewind",
        "delete",
    ];
    let mut names: Vec<String> = Vec::new();
    for u in used_tools {
        if !names.contains(u) {
            names.push(u.clone());
        }
    }
    for &b in BUILTINS {
        if !names.iter().any(|x| x == b) {
            names.push(b.to_string());
        }
    }
    let n = names.len().clamp(1, 28);
    let each = (total / n as u32).max(1);
    let mut left = total;
    names
        .into_iter()
        .take(n)
        .enumerate()
        .filter_map(|(i, name)| {
            if left == 0 {
                return None;
            }
            let tok = if i + 1 == n { left } else { each.min(left) };
            left = left.saturating_sub(tok);
            Some(CtxItem::single(name, "", tok))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::types::{Turn, TurnRunStatus};

    #[test]
    fn extract_turn_parts_excludes_subagent_messages_and_tools() {
        let mut state = AgentState::default();
        state.push_turn_for_test(Turn {
            id: "t1".into(),
            rollout_id: None,
            status: TurnRunStatus::Done,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
            items: vec![
                TurnItem::SubagentMessage {
                    child_id: "child-1".into(),
                    role: "explorer".into(),
                    text: "subagent only message should not count".into(),
                },
                TurnItem::SubagentTool {
                    child_id: "child-1".into(),
                    role: "explorer".into(),
                    tool_name: "bash".into(),
                    call_id: Some("sc-1".into()),
                    done: true,
                    is_error: false,
                },
            ],
        });
        let extracted = extract_turn_parts(&state);
        assert!(
            extracted.results.is_empty(),
            "子代理工具不得计入主上下文 results"
        );
        assert!(extracted.chat.is_empty(), "子代理消息不得计入主上下文 chat");
    }
}
