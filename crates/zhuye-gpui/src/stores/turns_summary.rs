//! Turn 工具参数摘要与工具输出/Diff 解析纯函数。

use zhuye_protocol::{ContentBlock, ToolOutput};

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

    let path = resolve_output_path(Some(&output.metadata), diff.as_deref());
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
    let path = resolve_output_path(output.get("metadata"), diff.as_deref());
    ToolOutputSummary {
        text: texts.join("\n"),
        diff,
        path,
    }
}

fn resolve_output_path(meta: Option<&serde_json::Value>, diff: Option<&str>) -> Option<String> {
    meta.and_then(|m| m.get("path").or_else(|| m.get("file_path")))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| diff.and_then(extract_path_from_diff))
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

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in s.char_indices().enumerate() {
        if count == max_chars {
            return format!("{}…", &s[..idx]);
        }
    }
    s.to_string()
}
