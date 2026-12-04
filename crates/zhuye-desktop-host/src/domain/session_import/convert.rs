//! 中间表示 IR 到烛夜原生 `RolloutRecord` 序列的转换层，以及原生 Rollout JSONL 摘要嗅探。

use std::collections::HashSet;
use std::path::Path;

use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord, TokenUsage, ToolOutput, TurnId};

use crate::domain::session_import::helpers::first_non_empty_line;
use crate::domain::session_import::model::{
    Entry, ImportError, ImportOptions, ImportSourceKind, ImportedSession, ImportedTurn, IrBlock,
    UserBlock,
};

/// 将解析好的 `ImportedSession` 转为标准 `RolloutRecord` 列表（首行为 `SessionMeta`）。
pub fn imported_to_records(session: &ImportedSession, opts: &ImportOptions) -> Vec<RolloutRecord> {
    let mut records = Vec::new();
    records.push(RolloutRecord::SessionMeta {
        parent_session_id: None,
        session_id: session.thread_id,
        model: session.model.clone(),
        started_at: session.started_at,
        workspace: session.workspace.clone(),
    });

    for entry in &session.entries {
        match entry {
            Entry::Turn(turn) => append_turn(&mut records, turn, session, opts),
            Entry::Compaction { summary, .. } => {
                records.push(RolloutRecord::Compaction {
                    turn_id: last_turn_id(&records),
                    strategy: "llm_summarize".to_string(),
                    removed_count: 0,
                    summary: summary.clone(),
                    before_tokens: 0,
                    after_tokens: 0,
                    context_snapshot: None,
                });
            }
        }
    }
    records
}

fn append_turn(
    records: &mut Vec<RolloutRecord>,
    turn: &ImportedTurn,
    session: &ImportedSession,
    opts: &ImportOptions,
) {
    if turn.is_empty() {
        return;
    }

    let user_blocks: Vec<ContentBlock> = turn
        .user
        .iter()
        .map(|b| match b {
            UserBlock::Text { text } => ContentBlock::Text { text: text.clone() },
            UserBlock::Image { data, mime_type } => ContentBlock::Image {
                data: data.clone(),
                mime_type: mime_type.clone(),
            },
        })
        .collect();
    if !user_blocks.is_empty() {
        records.push(RolloutRecord::Message {
            turn_id: turn.turn_id,
            role: MessageRole::User,
            content: serde_json::to_value(&user_blocks).unwrap_or(serde_json::Value::Null),
        });
    }

    let mut assistant_blocks = Vec::new();
    let mut seen_calls = HashSet::new();
    let mut pending_calls = HashSet::new();
    let mut after_result = false;

    for block in &turn.assistant {
        match block {
            IrBlock::Text { text } => {
                if !text.trim().is_empty() {
                    assistant_blocks.push(ContentBlock::Text { text: text.clone() });
                }
            }
            IrBlock::Thinking { text } => {
                if opts.include_thinking && !text.trim().is_empty() {
                    assistant_blocks.push(ContentBlock::Text {
                        text: format!("<thinking>\n{text}\n</thinking>"),
                    });
                }
            }
            IrBlock::ToolUse { id, name, args } => {
                if id.trim().is_empty() || name.trim().is_empty() {
                    continue;
                }
                if after_result {
                    seen_calls.clear();
                    pending_calls.clear();
                    after_result = false;
                }
                if !seen_calls.insert(id.clone()) {
                    continue;
                }
                pending_calls.insert(id.clone());
                assistant_blocks.push(ContentBlock::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    args: args.clone(),
                });
            }
            IrBlock::ToolResult {
                call_id,
                output,
                is_error,
            } => {
                if !pending_calls.remove(call_id) {
                    continue;
                }
                after_result = true;
                assistant_blocks.push(ContentBlock::ToolResult {
                    call_id: call_id.clone(),
                    output: ToolOutput {
                        content: vec![ContentBlock::Text {
                            text: output.clone(),
                        }],
                        is_error: *is_error,
                        metadata: serde_json::Value::Object(Default::default()),
                        elapsed_ms: 0,
                    },
                });
            }
        }
    }

    if !assistant_blocks.is_empty() {
        records.push(RolloutRecord::Message {
            turn_id: turn.turn_id,
            role: MessageRole::Assistant,
            content: serde_json::to_value(&assistant_blocks).unwrap_or(serde_json::Value::Null),
        });
    }

    if let Some(usage) = turn.usage {
        records.push(RolloutRecord::TokenCount {
            turn_id: turn.turn_id,
            usage: TokenUsage {
                input_tokens: usage.input_tokens.min(u32::MAX as u64) as u32,
                output_tokens: usage.output_tokens.min(u32::MAX as u64) as u32,
                cached_tokens: usage.cached_tokens.min(u32::MAX as u64) as u32,
                cache_write_tokens: usage.cache_write_tokens.min(u32::MAX as u64) as u32,
                total_tokens: usage
                    .input_tokens
                    .saturating_add(usage.output_tokens)
                    .min(u32::MAX as u64) as u32,
            },
            cost_usd: None,
            model: Some(session.model.clone()),
            provider: Some(session.kind.as_str().to_string()),
            at: turn.started_at.unwrap_or(session.started_at),
        });
    }
}

fn last_turn_id(records: &[RolloutRecord]) -> TurnId {
    records
        .iter()
        .rev()
        .find_map(|r| match r {
            RolloutRecord::Message { turn_id, .. }
            | RolloutRecord::Compaction { turn_id, .. }
            | RolloutRecord::TokenCount { turn_id, .. } => Some(*turn_id),
            _ => None,
        })
        .unwrap_or_default()
}

/// 探测文件首行是否为烛夜原生 `RolloutRecord::SessionMeta`。
pub fn probe_zhuye_rollout(path: &Path) -> bool {
    let Some(first) = first_non_empty_line(path) else {
        return false;
    };
    matches!(
        serde_json::from_str::<RolloutRecord>(&first),
        Ok(RolloutRecord::SessionMeta { .. })
    )
}

/// 从烛夜原生导出 JSONL 解析还原为可落盘 `RolloutRecord` 序列及概要。
pub fn parse_zhuye_rollout_file(
    path: &Path,
) -> Result<(ImportedSession, Vec<RolloutRecord>), ImportError> {
    let content = std::fs::read_to_string(path)?;
    let mut records = Vec::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(rec) = serde_json::from_str::<RolloutRecord>(line) {
            records.push(rec);
        }
    }
    let Some(RolloutRecord::SessionMeta {
        session_id,
        model,
        started_at,
        workspace,
        ..
    }) = records.first().cloned()
    else {
        return Err(ImportError::UnknownFormat(path.display().to_string()));
    };

    let mut turn_ids = HashSet::new();
    let mut user_preview = None;
    let mut fallback_preview = None;
    for r in &records {
        match r {
            RolloutRecord::Message {
                turn_id,
                role,
                content,
            } => {
                turn_ids.insert(*turn_id);
                if *role == MessageRole::User && user_preview.is_none() {
                    user_preview = extract_message_preview_from_json(content);
                } else if *role == MessageRole::Assistant && fallback_preview.is_none() {
                    fallback_preview = extract_message_preview_from_json(content);
                }
            }
            RolloutRecord::Compaction { summary, .. }
                if fallback_preview.is_none() && !summary.trim().is_empty() =>
            {
                fallback_preview = Some(summary.trim().chars().take(60).collect());
            }
            _ => {}
        }
    }
    let title = user_preview
        .or(fallback_preview)
        .or_else(|| zhuye_rollout::derive_title_from_body(&content));

    let session = ImportedSession {
        kind: ImportSourceKind::ZhuyeJsonl,
        source_id: session_id.to_string(),
        thread_id: session_id,
        model,
        started_at,
        workspace,
        title,
        entries: (0..turn_ids.len())
            .map(|_| Entry::Turn(ImportedTurn::empty()))
            .collect(),
        warnings: Vec::new(),
    };
    Ok((session, records))
}

fn extract_message_preview_from_json(content: &serde_json::Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("<thinking>") {
            return Some(trimmed.chars().take(60).collect());
        }
    }
    if let Some(arr) = content.as_array() {
        for item in arr {
            if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                let trimmed = t.trim();
                if !trimmed.is_empty() && !trimmed.starts_with("<thinking>") {
                    return Some(trimmed.chars().take(60).collect());
                }
            }
        }
    }
    None
}
