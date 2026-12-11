//! Reducer 待办清单（TodoWrite）与 Plan Markdown 任务复选框同步辅助函数（`reducer` 私有实现）。

use zhuye_protocol::event_msg::PlanStepStatus;
use zhuye_protocol::{ContentBlock, ToolOutput};

use crate::stores::types::{AgentState, PlanStepState, TodoItemState, TodoItemStatus};

/// 从 `TodoWrite` 参数或输出 `metadata.todos` 解析完整待办数组。
pub(in crate::stores) fn parse_todos_from_metadata(
    meta: &serde_json::Value,
) -> Option<Vec<TodoItemState>> {
    let arr = meta.get("todos")?.as_array()?;
    let mut todos = Vec::with_capacity(arr.len());
    for entry in arr {
        let Some(content) = entry
            .get("content")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let status = match entry.get("status").and_then(|v| v.as_str()).unwrap_or("") {
            "completed" => TodoItemStatus::Completed,
            "in_progress" => TodoItemStatus::InProgress,
            _ => TodoItemStatus::Pending,
        };
        let active_form = entry
            .get("activeForm")
            .or_else(|| entry.get("active_form"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        todos.push(TodoItemState {
            content: content.to_string(),
            status,
            active_form,
        });
    }
    Some(todos)
}

/// 当 `TodoWrite` 在 `ToolCallBegin` 阶段已携带完整参数时先行同步，避免等待长尾或失配延迟。
pub(super) fn apply_todos_from_tool_begin(
    state: &mut AgentState,
    tool_name: &str,
    args: &serde_json::Value,
) {
    if tool_name == "TodoWrite"
        && let Some(todos) = parse_todos_from_metadata(args)
    {
        state.current.todos = todos;
    }
}

/// 在 `TodoWrite` 成功收尾时覆盖同步 `state.todos`（支持 `metadata.todos` 与 `args.todos` 兜底）。
pub(super) fn apply_todos_from_tool_end(
    state: &mut AgentState,
    tool_name: Option<&str>,
    is_error: bool,
    output: &ToolOutput,
    final_args: Option<&serde_json::Value>,
) {
    if is_error {
        return;
    }
    let looks_like_todowrite_result = tool_name.is_none()
        && output
            .metadata
            .get("todos")
            .and_then(|v| v.as_array())
            .is_some()
        && (final_args
            .and_then(|a| a.get("todos"))
            .and_then(|v| v.as_array())
            .is_some()
            || output.content.iter().any(|b| match b {
                ContentBlock::Text { text } => {
                    let trimmed = text.trim();
                    trimmed.starts_with("Wrote ") && trimmed.contains("todo")
                }
                _ => false,
            }));
    if tool_name != Some("TodoWrite") && !looks_like_todowrite_result {
        return;
    }
    if let Some(todos) = parse_todos_from_metadata(&output.metadata)
        .or_else(|| final_args.and_then(parse_todos_from_metadata))
    {
        state.current.todos = todos;
    }
}

/// 从 Plan Markdown（草稿或终稿）解析显式 `- [ ]` / `- [~]` / `- [x]` 任务复选框并投影到 `plan_steps`。
/// 仅在当前不存在引擎原语 `PlanStep` 事件时生效，避免覆盖显式步骤进度；一旦 `TodoWrite` 写入 `state.todos`，胶囊与检查器优先展示 `todos`。
pub(in crate::stores) fn sync_plan_steps_from_markdown(
    steps: &mut Vec<PlanStepState>,
    markdown: &str,
) {
    if !steps.is_empty() && !steps.iter().all(|s| s.plan_id == "md-plan") {
        return;
    }
    let mut parsed = Vec::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some((status, title)) = parse_checkbox_line(trimmed) {
            parsed.push(PlanStepState {
                plan_id: "md-plan".to_string(),
                index: parsed.len(),
                title,
                status,
            });
        }
    }
    if !parsed.is_empty() || steps.iter().all(|s| s.plan_id == "md-plan") {
        *steps = parsed;
    }
}

fn parse_checkbox_line(trimmed: &str) -> Option<(PlanStepStatus, String)> {
    let rest = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))?;
    let (status, label) = if let Some(t) = rest.strip_prefix("[ ] ") {
        (PlanStepStatus::Pending, t)
    } else if let Some(t) = rest
        .strip_prefix("[~] ")
        .or_else(|| rest.strip_prefix("[/] "))
    {
        (PlanStepStatus::InProgress, t)
    } else {
        let t = rest
            .strip_prefix("[x] ")
            .or_else(|| rest.strip_prefix("[X] "))?;
        (PlanStepStatus::Done, t)
    };
    let clean = label.trim();
    if clean.is_empty() {
        return None;
    }
    Some((status, clean.to_string()))
}
