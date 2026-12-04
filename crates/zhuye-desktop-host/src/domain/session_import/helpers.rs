//! 外部会话解析共享辅助函数（主目录探测、时间解析、递归扫描、文本展平与确定性 ID 映射）。

use std::collections::HashSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;
use zhuye_protocol::ThreadId;

use crate::domain::codec::base64_decode;
use crate::domain::session_import::model::{Entry, ImportedTurn, IrBlock, UserBlock};

/// 解析当前用户主目录（依次检查 `HOME` / `USERPROFILE` / `dirs::home_dir()`），兼容隔离测试环境变量。
pub fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(dirs::home_dir)
}

/// 读取文本文件第一条非空行用于轻量格式嗅探。
pub fn first_non_empty_line(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let mut buf = String::new();
    while reader.read_line(&mut buf).ok()? > 0 {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        buf.clear();
    }
    None
}

/// 解析时间戳字符串（RFC 3339 或整数秒/毫秒）。
pub fn parse_timestamp(raw: &str) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(num) = s.parse::<i64>() {
        return if num.abs() > 10_000_000_000 {
            DateTime::from_timestamp_millis(num)
        } else {
            DateTime::from_timestamp(num, 0)
        };
    }
    None
}

/// 递归收集目录下所有 `.jsonl` 文件，canonicalize 追踪防符号链接循环。
pub fn collect_jsonl_recursive(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    let mut visited = HashSet::new();
    while let Some(cur) = pending.pop() {
        let Ok(real) = cur.canonicalize() else {
            continue;
        };
        if !visited.insert(real) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths.into_iter().rev() {
            if p.is_dir() {
                pending.push(p);
            } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// 根据来源原始 ID 或回退种子计算确定性 `ThreadId`；若源并非合法 UUID 则标记 `false` 以便记警告。
pub fn resolve_thread_id(raw_id: Option<&str>, fallback_seed: &str) -> (ThreadId, bool) {
    if let Some(id) = raw_id {
        let cleaned = id.strip_prefix("sess_").unwrap_or(id).trim();
        if let Ok(u) = uuid::Uuid::parse_str(cleaned) {
            return (ThreadId(u), true);
        }
    }
    let key = raw_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_seed);
    let mut b = fnv128_bytes(key.as_bytes());
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    (ThreadId(uuid::Uuid::from_bytes(b)), false)
}

fn fnv128_bytes(data: &[u8]) -> [u8; 16] {
    let mut h: u128 = 0x6c62272e07bb0142_62b821756295c58d;
    const PRIME: u128 = 0x0000000001000000_000000000000013b;
    for &byte in data {
        h ^= byte as u128;
        h = h.wrapping_mul(PRIME);
    }
    h.to_le_bytes()
}

/// 从 JSON 字符串或内容块数组中拼接纯文本。
pub fn extract_text_value(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => {
            if s.trim().is_empty() {
                None
            } else {
                Some(s.clone())
            }
        }
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .filter_map(|item| {
                    item.get("text")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                        .map(str::to_string)
                })
                .filter(|s| !s.trim().is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

/// 将任意 JSON 工具结果展平为文本。
pub fn flatten_tool_output(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| serde_json::to_string(item).ok())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// 解码 `data:<mime>;base64,<payload>` URL 为 `UserBlock::Image`。
pub fn decode_image_data_url(raw: &str) -> Option<UserBlock> {
    let rest = raw.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.contains(";base64") {
        return None;
    }
    let mime = meta.split(';').next().unwrap_or("image/png").trim();
    let data = base64_decode(payload)?;
    if data.is_empty() {
        return None;
    }
    Some(UserBlock::Image {
        data,
        mime_type: mime.to_string(),
    })
}

/// 从已解析的 IR 提取首句人类可读标题摘要（优先用户首条文本，无用户文本时回退助手文本、思考或压缩摘要）。
pub fn derive_preview_from_entries(entries: &[Entry], max_chars: usize) -> String {
    fn normalize_preview(raw: &str, max_chars: usize) -> Option<String> {
        let single = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        (!single.is_empty()).then(|| truncate_chars(&single, max_chars))
    }

    for entry in entries {
        if let Entry::Turn(turn) = entry {
            for block in &turn.user {
                if let UserBlock::Text { text } = block
                    && let Some(preview) = normalize_preview(text, max_chars)
                {
                    return preview;
                }
            }
        }
    }
    for entry in entries {
        if let Entry::Turn(turn) = entry {
            for block in &turn.assistant {
                if let IrBlock::Text { text } = block
                    && let Some(preview) = normalize_preview(text, max_chars)
                {
                    return preview;
                }
            }
        }
    }
    for entry in entries {
        match entry {
            Entry::Turn(turn) => {
                for block in &turn.assistant {
                    if let IrBlock::Thinking { text } = block
                        && let Some(preview) = normalize_preview(text, max_chars)
                    {
                        return preview;
                    }
                }
            }
            Entry::Compaction { summary, .. } => {
                if let Some(preview) = normalize_preview(summary, max_chars) {
                    return preview;
                }
            }
        }
    }
    String::new()
}

/// 按字符边界安全截断展示文本。
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// 将非空的当前在建对话轮刷入条目列表。
pub fn flush_turn(entries: &mut Vec<Entry>, current: &mut Option<ImportedTurn>) {
    if let Some(turn) = current.take()
        && !turn.is_empty()
    {
        entries.push(Entry::Turn(turn));
    }
}
