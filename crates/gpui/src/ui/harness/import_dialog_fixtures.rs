//! 外部会话导入 JSONL fixture 构造（测试专用，供 `import_dialog_tests` 复用）。
//!
//! 统一经 `serde_json` 序列化落盘：真实临时路径在 Windows 下含反斜杠，
//! 裸拼进 JSON 字符串会产生非法转义（`\U` 等）导致解析器整行跳过、探测失败。

use std::path::Path;

/// 按序将 JSON 值写成 JSONL 文件（每行一个合法 JSON 对象）。
fn write_jsonl(dir: &Path, file_name: String, lines: Vec<serde_json::Value>) {
    let body = lines
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(dir.join(file_name), format!("{body}\n")).unwrap();
}

/// 构造「仅含助手回复」的 claude_code 与 codex 历史会话 fixture。
///
/// claude 首条 user 行含 `cwd`（探测扫描命中即提取会话 ID），codex 的
/// `<environment_context>` 注入行默认被丢弃，两条会话均只派生助手文本标题。
pub(crate) fn write_assistant_only_history_fixtures(
    claude_dir: &Path,
    codex_dir: &Path,
    ws_str: &str,
    tid: &str,
    codex_tid: &str,
) {
    write_jsonl(
        claude_dir,
        format!("{tid}.jsonl"),
        vec![
            serde_json::json!({
                "type": "user",
                "sessionId": tid,
                "timestamp": "2026-06-01T08:00:00Z",
                "cwd": ws_str,
                "message": {"role": "user", "content": "旧历史工作区问题"},
            }),
            serde_json::json!({
                "type": "assistant",
                "sessionId": tid,
                "timestamp": "2026-06-01T08:00:02Z",
                "message": {
                    "role": "assistant",
                    "model": "anthropic/claude-sonnet-4-5",
                    "content": [{"type": "text", "text": "历史答案"}],
                },
            }),
        ],
    );
    write_jsonl(
        codex_dir,
        format!("rollout-{codex_tid}.jsonl"),
        vec![
            serde_json::json!({
                "timestamp": "2026-12-03T16:34:50Z",
                "type": "session_meta",
                "payload": {"id": codex_tid, "cwd": ws_str},
            }),
            serde_json::json!({
                "timestamp": "2026-12-03T16:34:50Z",
                "type": "turn_context",
                "payload": {"model": "gpt-6.2-sol", "cwd": ws_str},
            }),
            serde_json::json!({
                "timestamp": "2026-12-03T16:34:50Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{
                        "type": "input_text",
                        "text": format!(
                            "<environment_context><cwd>{ws_str}</cwd></environment_context>"
                        ),
                    }],
                },
            }),
            serde_json::json!({
                "timestamp": "2026-12-03T16:34:55Z",
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "assistant",
                    "content": [{
                        "type": "output_text",
                        "text": "我会先检查历史工作区导入流程",
                    }],
                },
            }),
        ],
    );
}
