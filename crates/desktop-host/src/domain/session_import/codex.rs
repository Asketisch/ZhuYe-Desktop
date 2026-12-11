//! `"codex"` 本地会话 JSONL 解析器（`$HOME/.codex/sessions/**/*.jsonl`）。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::domain::session_import::helpers::{
    collect_jsonl_recursive, decode_image_data_url, first_non_empty_line, flatten_tool_output,
    flush_turn, parse_timestamp, resolve_thread_id, user_home_dir,
};
use crate::domain::session_import::model::{
    Entry, ImportError, ImportOptions, ImportSourceKind, ImportWarning, ImportedSession,
    ImportedTurn, ImportedUsage, IrBlock, UserBlock,
};

const INJECTED_PREFIXES: &[&str] = &[
    "<environment_context>",
    "<user_instructions>",
    "<permissions instructions>",
    "<skills_instructions>",
    "<apps_instructions>",
    "<app_instructions>",
    "<collaboration_mode>",
    "<model_switch>",
    "<turn_aborted>",
    "<codex_internal_context>",
    "<turn_context>",
    "# AGENTS.md instructions",
];

fn is_injected(text: &str) -> bool {
    let trimmed = text.trim_start();
    INJECTED_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

/// 探测文件首条非空行是否为 `"codex"` 会话头（`type == "session_meta"` 且含 `payload` 对象）。
pub fn probe(path: &Path) -> bool {
    let Some(first) = first_non_empty_line(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&first) else {
        return false;
    };
    v.get("type").and_then(Value::as_str) == Some("session_meta")
        && v.get("payload").is_some_and(Value::is_object)
}

/// 扫描默认目录下全部可用 `"codex"` JSONL 会话文件。
pub fn discover() -> Vec<PathBuf> {
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    discover_in(&home)
}

/// 在指定主目录下扫描 `"codex"` JSONL 会话文件（便于隔离环境单元测试）。
pub fn discover_in(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".codex").join("sessions");
    collect_jsonl_recursive(&root)
}

/// 读取并解析磁盘上的 `"codex"` JSONL 会话文件。
pub fn parse_file(path: &Path, opts: &ImportOptions) -> Result<ImportedSession, ImportError> {
    let content = std::fs::read_to_string(path)?;
    let display = path.display().to_string();
    let stem = path.file_stem().and_then(|s| s.to_str());
    parse_lines(&content, &display, stem, opts)
}

/// 纯文本行解析主循环（独立导出供单测直接注入文本）。
pub fn parse_lines(
    content: &str,
    display: &str,
    file_stem: Option<&str>,
    opts: &ImportOptions,
) -> Result<ImportedSession, ImportError> {
    let mut warnings = Vec::new();
    let mut raw_session_id: Option<String> = None;
    let mut started_at: Option<DateTime<Utc>> = None;
    let mut workspace: Option<String> = None;
    let mut model: Option<String> = None;

    let mut entries: Vec<Entry> = Vec::new();
    let mut pending_injected: Vec<String> = Vec::new();
    let mut current: Option<ImportedTurn> = None;

    for (idx, raw) in content.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            warnings.push(ImportWarning::new(
                "malformed-line",
                format!("{display}:{lineno} 非合法 JSON，已跳过"),
            ));
            continue;
        };

        let line_ts = v
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp);
        if started_at.is_none() {
            started_at = line_ts;
        }
        let payload = v.get("payload").unwrap_or(&Value::Null);

        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_meta" => {
                if raw_session_id.is_none() {
                    raw_session_id = payload
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                if started_at.is_none() {
                    started_at = payload
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_timestamp);
                }
                if workspace.is_none() {
                    workspace = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                if model.is_none() {
                    model = payload
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
            }
            "turn_context" => {
                if model.is_none() {
                    model = payload
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                if workspace.is_none() {
                    workspace = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
            }
            "compacted" => {
                if let Some(summary) = extract_compaction_summary(payload) {
                    flush_turn(&mut entries, &mut current);
                    entries.push(Entry::Compaction {
                        summary,
                        at: line_ts,
                    });
                }
            }
            "token_usage_record" => {
                if let Some(u) = parse_codex_usage(payload) {
                    let turn = current.get_or_insert_with(|| {
                        let mut t = ImportedTurn::empty();
                        t.started_at = line_ts;
                        t
                    });
                    turn.usage = Some(u);
                }
            }
            "response_item" => {
                handle_response_item(
                    payload,
                    line_ts,
                    display,
                    lineno,
                    opts,
                    &mut pending_injected,
                    &mut entries,
                    &mut current,
                    &mut warnings,
                );
            }
            _ => {}
        }
    }

    flush_turn(&mut entries, &mut current);

    let raw_source = raw_session_id
        .as_deref()
        .or(file_stem)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(display);
    let (thread_id, is_uuid) =
        resolve_thread_id(raw_session_id.as_deref().or(file_stem), raw_source);
    if !is_uuid {
        warnings.push(ImportWarning::new(
            "derived-uuid",
            format!("源标识 `{raw_source}` 非标准 UUID，已映射确定性会话 ID"),
        ));
    }

    Ok(ImportedSession {
        kind: ImportSourceKind::Codex,
        source_id: raw_source.to_string(),
        thread_id,
        model: model.unwrap_or_else(|| "openai/imported".to_string()),
        started_at: started_at.unwrap_or_else(Utc::now),
        workspace,
        title: None,
        entries,
        warnings,
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_response_item(
    payload: &Value,
    line_ts: Option<DateTime<Utc>>,
    display: &str,
    lineno: usize,
    opts: &ImportOptions,
    pending_injected: &mut Vec<String>,
    entries: &mut Vec<Entry>,
    current: &mut Option<ImportedTurn>,
    warnings: &mut Vec<ImportWarning>,
) {
    match payload.get("type").and_then(Value::as_str).unwrap_or("") {
        "message" => {
            let role = payload.get("role").and_then(Value::as_str).unwrap_or("");
            let content = payload.get("content").and_then(Value::as_array);
            let Some(parts) = content else {
                return;
            };
            match role {
                "developer" | "system" => {
                    if opts.keep_injected {
                        let txt = collect_codex_text(parts);
                        if !txt.trim().is_empty() {
                            pending_injected.push(txt);
                        }
                    }
                }
                "user" => {
                    let blocks = extract_user_blocks(parts, opts.keep_injected, pending_injected);
                    if !blocks.is_empty() {
                        flush_turn(entries, current);
                        let mut turn = ImportedTurn::empty();
                        turn.started_at = line_ts;
                        turn.user = blocks;
                        *current = Some(turn);
                    }
                }
                "assistant" => {
                    let txt = collect_codex_text(parts);
                    if !txt.trim().is_empty() {
                        let turn = current.get_or_insert_with(|| {
                            let mut t = ImportedTurn::empty();
                            t.started_at = line_ts;
                            t
                        });
                        turn.assistant.push(IrBlock::Text { text: txt });
                    }
                }
                _ => {}
            }
        }
        "function_call" => {
            let id = payload
                .get("call_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args_raw = payload
                .get("arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let args = serde_json::from_str::<Value>(args_raw)
                .unwrap_or_else(|_| serde_json::json!({ "raw": args_raw }));
            if !id.is_empty() && !name.is_empty() {
                let turn = current.get_or_insert_with(|| {
                    let mut t = ImportedTurn::empty();
                    t.started_at = line_ts;
                    t
                });
                turn.assistant.push(IrBlock::ToolUse { id, name, args });
            }
        }
        "custom_tool_call" => {
            let id = payload
                .get("call_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let input_val = payload.get("input").cloned().unwrap_or(Value::Null);
            let args = match input_val {
                Value::String(s) => serde_json::json!({ "input": s }),
                other => other,
            };
            if !id.is_empty() && !name.is_empty() {
                let turn = current.get_or_insert_with(|| {
                    let mut t = ImportedTurn::empty();
                    t.started_at = line_ts;
                    t
                });
                turn.assistant.push(IrBlock::ToolUse { id, name, args });
            }
        }
        "function_call_output" | "custom_tool_call_output" => {
            let call_id = payload
                .get("call_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if call_id.is_empty() {
                return;
            }
            let output = flatten_tool_output(payload.get("output").unwrap_or(&Value::Null));
            let turn = current.get_or_insert_with(|| {
                let mut t = ImportedTurn::empty();
                t.started_at = line_ts;
                t
            });
            turn.assistant.push(IrBlock::ToolResult {
                call_id,
                output,
                is_error: false,
            });
        }
        "reasoning" => {
            let texts: Vec<String> = payload
                .get("summary")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|s| s.get("text").and_then(Value::as_str).map(str::to_string))
                .filter(|t| !t.trim().is_empty())
                .collect();
            if texts.is_empty() {
                if payload
                    .get("encrypted_content")
                    .and_then(Value::as_str)
                    .is_some()
                {
                    warnings.push(ImportWarning::new(
                        "encrypted-reasoning",
                        format!("{display}:{lineno} reasoning 已加密，已跳过"),
                    ));
                }
                return;
            }
            let turn = current.get_or_insert_with(|| {
                let mut t = ImportedTurn::empty();
                t.started_at = line_ts;
                t
            });
            turn.assistant.push(IrBlock::Thinking {
                text: texts.join("\n"),
            });
        }
        _ => {}
    }
}

fn collect_codex_text(parts: &[Value]) -> String {
    parts
        .iter()
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_user_blocks(
    parts: &[Value],
    keep_injected: bool,
    pending_injected: &mut Vec<String>,
) -> Vec<UserBlock> {
    let mut blocks = Vec::new();
    for p in parts {
        match p.get("type").and_then(Value::as_str).unwrap_or("") {
            "input_text" | "text" => {
                let Some(text) = p.get("text").and_then(Value::as_str) else {
                    continue;
                };
                if text.trim().is_empty() {
                    continue;
                }
                if is_injected(text) {
                    if keep_injected {
                        pending_injected.push(text.to_string());
                    }
                    continue;
                }
                for ctx in pending_injected.drain(..) {
                    blocks.push(UserBlock::Text { text: ctx });
                }
                blocks.push(UserBlock::Text {
                    text: text.to_string(),
                });
            }
            "input_image" | "image" => {
                if let Some(url) = p.get("image_url").and_then(Value::as_str)
                    && let Some(img) = decode_image_data_url(url)
                {
                    blocks.push(img);
                }
            }
            _ => {}
        }
    }
    blocks
}

fn extract_compaction_summary(payload: &Value) -> Option<String> {
    if let Some(msg) = payload.get("message") {
        if let Some(s) = msg.as_str()
            && !s.trim().is_empty()
        {
            return Some(s.to_string());
        }
        if let Some(arr) = msg.get("content").and_then(Value::as_array) {
            let txt = collect_codex_text(arr);
            if !txt.trim().is_empty() {
                return Some(txt);
            }
        }
        if let Some(txt) = msg.get("content").and_then(Value::as_str)
            && !txt.trim().is_empty()
        {
            return Some(txt.to_string());
        }
    }
    payload
        .get("summary")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

fn parse_codex_usage(payload: &Value) -> Option<ImportedUsage> {
    let u = payload
        .get("turn_token_usage")
        .or_else(|| payload.get("usage"))
        .unwrap_or(payload);
    let total_in = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u
        .get("cached_input_tokens")
        .or_else(|| u.get("cached_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(total_in);
    let out = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    if total_in == 0 && out == 0 {
        return None;
    }
    Some(ImportedUsage {
        input_tokens: total_in,
        output_tokens: out,
        cached_tokens: cached,
        cache_write_tokens: 0,
    })
}
