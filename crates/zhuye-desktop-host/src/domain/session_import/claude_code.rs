//! `claude_code` 本地对话 JSONL 解析器（`$HOME/.claude/projects/<project>/<uuid>.jsonl`）。

use std::io::BufRead;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::domain::codec::base64_decode;
use crate::domain::session_import::helpers::{
    extract_text_value, flatten_tool_output, flush_turn, parse_timestamp, resolve_thread_id,
    user_home_dir,
};
use crate::domain::session_import::model::{
    Entry, ImportError, ImportOptions, ImportSourceKind, ImportWarning, ImportedSession,
    ImportedTurn, ImportedUsage, IrBlock, UserBlock,
};

const INJECTED_PREFIXES: &[&str] = &[
    "<command-name>",
    "<command-message>",
    "<local-command",
    "Caveat:",
    "<system-reminder>",
];

fn is_injected(text: &str) -> bool {
    let trimmed = text.trim_start();
    INJECTED_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

/// 探测文件前 12 条非空行中是否为 `claude_code` 格式（带顶层 `type` 与 `sessionId`）。
pub fn probe(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut reader = std::io::BufReader::new(file);
    let mut buf = String::new();
    let mut checked = 0usize;
    while checked < 12 {
        buf.clear();
        let Ok(n) = reader.read_line(&mut buf) else {
            return false;
        };
        if n == 0 {
            break;
        }
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            continue;
        }
        checked += 1;
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            return false;
        };
        if v.get("type").is_some_and(Value::is_string) && v.get("sessionId").is_some() {
            return true;
        }
    }
    false
}

/// 扫描默认目录下全部可用会话文件（按文件名稳定排序）。
pub fn discover() -> Vec<PathBuf> {
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    discover_in(&home)
}

/// 在指定主目录下扫描 `claude_code` 会话文件（便于隔离环境单元测试）。
pub fn discover_in(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let projects = home.join(".claude").join("projects");
    let Ok(project_dirs) = std::fs::read_dir(projects) else {
        return out;
    };
    let mut dirs: Vec<_> = project_dirs.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut jsonls: Vec<PathBuf> = files
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("jsonl"))
            .collect();
        jsonls.sort();
        out.extend(jsonls);
    }
    out
}

/// 读取并解析磁盘上的 `claude_code` JSONL 文件。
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
    let mut first_session_id: Option<String> = None;
    let mut started_at: Option<DateTime<Utc>> = None;
    let mut workspace: Option<String> = None;
    let mut model: Option<String> = None;
    let mut title: Option<String> = None;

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

        if first_session_id.is_none() {
            first_session_id = v
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        if started_at.is_none() {
            started_at = v
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(parse_timestamp);
        }
        if workspace.is_none() {
            workspace = v
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }

        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "ai-title" | "custom-title" => {
                title = v
                    .get("aiTitle")
                    .or_else(|| v.get("customTitle"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or(title);
            }
            "user" => {
                if v.get("isSidechain").and_then(Value::as_bool) == Some(true)
                    && !opts.include_sidechain
                {
                    continue;
                }
                let Some(message) = v.get("message") else {
                    continue;
                };
                if message.get("role").and_then(Value::as_str) != Some("user") {
                    continue;
                }
                let ts = v
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp);
                let content_val = message.get("content").unwrap_or(&Value::Null);
                if v.get("isCompactSummary").and_then(Value::as_bool) == Some(true) {
                    if let Some(summary) = extract_text_value(content_val) {
                        flush_turn(&mut entries, &mut current);
                        entries.push(Entry::Compaction { summary, at: ts });
                    }
                    continue;
                }
                if v.get("isMeta").and_then(Value::as_bool) == Some(true)
                    || matches!(content_val, Value::String(s) if is_injected(s))
                {
                    if opts.keep_injected
                        && let Some(t) = extract_text_value(content_val)
                    {
                        pending_injected.push(t);
                    }
                    continue;
                }
                handle_user_content(
                    content_val,
                    ts,
                    display,
                    lineno,
                    &mut pending_injected,
                    &mut entries,
                    &mut current,
                    &mut warnings,
                );
            }
            "assistant" => {
                if v.get("isSidechain").and_then(Value::as_bool) == Some(true)
                    && !opts.include_sidechain
                {
                    continue;
                }
                let Some(message) = v.get("message") else {
                    continue;
                };
                if message.get("role").and_then(Value::as_str) != Some("assistant") {
                    continue;
                }
                if model.is_none() {
                    model = message
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                }
                let ts = v
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp);
                let turn = current.get_or_insert_with(|| {
                    let mut t = ImportedTurn::empty();
                    t.started_at = ts;
                    t
                });
                if let Some(blocks) = message.get("content").and_then(Value::as_array) {
                    append_assistant_blocks(blocks, &mut turn.assistant);
                } else if let Some(text) = message.get("content").and_then(Value::as_str)
                    && !text.is_empty()
                {
                    turn.assistant.push(IrBlock::Text {
                        text: text.to_string(),
                    });
                }
                if let Some(u) = parse_claude_usage(message.get("usage")) {
                    merge_turn_usage(&mut turn.usage, u);
                }
            }
            _ => {}
        }
    }

    flush_turn(&mut entries, &mut current);

    let raw_source = file_stem
        .filter(|s| !s.trim().is_empty())
        .or(first_session_id.as_deref())
        .unwrap_or(display);
    let (thread_id, is_uuid) =
        resolve_thread_id(first_session_id.as_deref().or(file_stem), raw_source);
    if !is_uuid {
        warnings.push(ImportWarning::new(
            "derived-uuid",
            format!("源标识 `{raw_source}` 非标准 UUID，已映射确定性会话 ID"),
        ));
    }

    Ok(ImportedSession {
        kind: ImportSourceKind::ClaudeCode,
        source_id: raw_source.to_string(),
        thread_id,
        model: model.unwrap_or_else(|| "anthropic/imported".to_string()),
        started_at: started_at.unwrap_or_else(Utc::now),
        workspace,
        title,
        entries,
        warnings,
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_user_content(
    content: &Value,
    ts: Option<DateTime<Utc>>,
    display: &str,
    lineno: usize,
    pending_injected: &mut Vec<String>,
    entries: &mut Vec<Entry>,
    current: &mut Option<ImportedTurn>,
    warnings: &mut Vec<ImportWarning>,
) {
    match content {
        Value::String(s) if !s.trim().is_empty() => {
            flush_turn(entries, current);
            let mut turn = ImportedTurn::empty();
            turn.started_at = ts;
            for ctx in pending_injected.drain(..) {
                turn.user.push(UserBlock::Text { text: ctx });
            }
            turn.user.push(UserBlock::Text { text: s.clone() });
            *current = Some(turn);
        }
        Value::Array(items) => {
            let mut prompt = Vec::new();
            let mut results = Vec::new();
            for b in items {
                match b.get("type").and_then(Value::as_str).unwrap_or("") {
                    "tool_result" => {
                        let call_id = b
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if call_id.is_empty() {
                            warnings.push(ImportWarning::new(
                                "missing-call-id",
                                format!("{display}:{lineno} tool_result 缺少 tool_use_id，已跳过"),
                            ));
                            continue;
                        }
                        let output = flatten_tool_output(b.get("content").unwrap_or(&Value::Null));
                        let is_error = b.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                        results.push(IrBlock::ToolResult {
                            call_id,
                            output,
                            is_error,
                        });
                    }
                    "text" => {
                        if let Some(t) = b.get("text").and_then(Value::as_str)
                            && !t.trim().is_empty()
                        {
                            prompt.push(UserBlock::Text {
                                text: t.to_string(),
                            });
                        }
                    }
                    "image" => {
                        if let Some(img) = map_claude_image(b) {
                            prompt.push(img);
                        } else {
                            warnings.push(ImportWarning::new(
                                "unsupported-image",
                                format!("{display}:{lineno} 图片块缺少有效 base64 数据，已跳过"),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            if !prompt.is_empty() {
                flush_turn(entries, current);
                let mut turn = ImportedTurn::empty();
                turn.started_at = ts;
                for ctx in pending_injected.drain(..) {
                    turn.user.push(UserBlock::Text { text: ctx });
                }
                turn.user.extend(prompt);
                *current = Some(turn);
            }
            if !results.is_empty() {
                let turn = current.get_or_insert_with(|| {
                    let mut t = ImportedTurn::empty();
                    t.started_at = ts;
                    t
                });
                turn.assistant.extend(results);
            }
        }
        _ => {}
    }
}

fn map_claude_image(block: &Value) -> Option<UserBlock> {
    let src = block.get("source")?;
    if src.get("type").and_then(Value::as_str) != Some("base64") {
        return None;
    }
    let data_str = src.get("data").and_then(Value::as_str)?;
    let data = base64_decode(data_str)?;
    if data.is_empty() {
        return None;
    }
    let mime = src
        .get("media_type")
        .and_then(Value::as_str)
        .unwrap_or("image/png");
    Some(UserBlock::Image {
        data,
        mime_type: mime.to_string(),
    })
}

fn append_assistant_blocks(blocks: &[Value], out: &mut Vec<IrBlock>) {
    for b in blocks {
        match b.get("type").and_then(Value::as_str).unwrap_or("") {
            "text" => {
                if let Some(t) = b.get("text").and_then(Value::as_str)
                    && !t.is_empty()
                {
                    out.push(IrBlock::Text {
                        text: t.to_string(),
                    });
                }
            }
            "thinking" => {
                if let Some(t) = b.get("thinking").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    out.push(IrBlock::Thinking {
                        text: t.to_string(),
                    });
                }
            }
            "tool_use" => {
                let id = b
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = b
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = b
                    .get("input")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default()));
                if !id.is_empty() && !name.is_empty() {
                    out.push(IrBlock::ToolUse { id, name, args });
                }
            }
            _ => {}
        }
    }
}

fn parse_claude_usage(val: Option<&Value>) -> Option<ImportedUsage> {
    let obj = val?.as_object()?;
    let raw_in = obj.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cache_read = obj
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = obj
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let out = obj
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total_in = raw_in
        .saturating_add(cache_read)
        .saturating_add(cache_write);
    if total_in == 0 && out == 0 {
        return None;
    }
    Some(ImportedUsage {
        input_tokens: total_in,
        output_tokens: out,
        cached_tokens: cache_read,
        cache_write_tokens: cache_write,
    })
}

fn merge_turn_usage(slot: &mut Option<ImportedUsage>, next: ImportedUsage) {
    match slot {
        Some(prev) => {
            prev.input_tokens = prev.input_tokens.saturating_add(next.input_tokens);
            prev.output_tokens = prev.output_tokens.saturating_add(next.output_tokens);
            prev.cached_tokens = prev.cached_tokens.saturating_add(next.cached_tokens);
            prev.cache_write_tokens = prev
                .cache_write_tokens
                .saturating_add(next.cache_write_tokens);
        }
        None => *slot = Some(next),
    }
}
