//! 活动聚合区顶部摘要格式化：运行态优先展示当前正在执行的工作，完成态汇总命令与思考次数。

use gpui_kit::App;

use crate::stores::types::ToolCallStatus;
use crate::ui::conversation::activity::{ActivityEntry, ActivityStep};
use crate::ui::primitives::{tr, tr_vars};

/// 活动聚合区头部展示状态快照。
pub(crate) struct ActivityHeaderSummary {
    pub label: String,
    pub running: bool,
    pub errors: usize,
    pub completed: usize,
    pub total: usize,
}

/// 生成外层可折叠活动条的摘要与进度统计。
pub(crate) fn format_activity_summary(
    entries: &[ActivityEntry],
    turn_streaming: bool,
    cx: &App,
) -> ActivityHeaderSummary {
    let mut tool_count = 0usize;
    let mut thinking_count = 0usize;
    let mut errors = 0usize;
    let mut completed = 0usize;
    let mut active_tool: Option<&ActivityStep> = None;
    let mut thinking_running = false;
    let mut unique_names: Vec<&str> = Vec::new();

    for entry in entries {
        match entry {
            ActivityEntry::Tool(step) => {
                tool_count += 1;
                if step.status == ToolCallStatus::Running {
                    active_tool = Some(step);
                } else {
                    completed += 1;
                }
                if step.is_error {
                    errors += 1;
                }
                if !step.tool_name.is_empty() && !unique_names.contains(&step.tool_name.as_str()) {
                    unique_names.push(step.tool_name.as_str());
                }
            }
            ActivityEntry::Thinking(th) => {
                thinking_count += 1;
                if turn_streaming && th.ended_at.is_none() {
                    thinking_running = true;
                } else {
                    completed += 1;
                }
            }
        }
    }

    let running = active_tool.is_some() || thinking_running || turn_streaming;
    let label = if let Some(step) = active_tool {
        let work = format_active_tool_work(step);
        tr_vars("chat.activityGroup.running", &[("label", work)], cx)
    } else if thinking_running {
        let active = tr("chat.thinkingActive", cx);
        tr_vars("chat.activityGroup.running", &[("label", active)], cx)
    } else if turn_streaming {
        let active = tr("chat.inProgress", cx);
        tr_vars("chat.activityGroup.running", &[("label", active)], cx)
    } else {
        format_completed_summary(tool_count, thinking_count, &unique_names, cx)
    };

    ActivityHeaderSummary {
        label,
        running,
        errors,
        completed,
        total: entries.len(),
    }
}

fn format_active_tool_work(step: &ActivityStep) -> String {
    let preview = compact_args_preview(&step.args_summary);
    if preview.is_empty() {
        return step.tool_name.clone();
    }
    if is_shell_tool(&step.tool_name) {
        preview
    } else {
        format!("{}: {preview}", step.tool_name)
    }
}

fn is_shell_tool(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "bash" | "shell" | "sh" | "zsh" | "cmd" | "powershell" | "exec_command"
    )
}

fn format_completed_summary(
    tool_count: usize,
    thinking_count: usize,
    unique_names: &[&str],
    cx: &App,
) -> String {
    if tool_count == 0 {
        return tr_vars(
            "chat.activityGroup.thinking",
            &[("count", thinking_count.to_string())],
            cx,
        );
    }
    let names_preview = {
        let head = unique_names
            .iter()
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        if unique_names.len() > 3 {
            format!("{head} (+{})", unique_names.len() - 3)
        } else {
            head
        }
    };
    if thinking_count > 0 {
        if unique_names.len() == 1 {
            tr_vars(
                "chat.activityGroup.mixedNamed",
                &[
                    ("name", unique_names[0].to_string()),
                    ("tools", tool_count.to_string()),
                    ("thinking", thinking_count.to_string()),
                ],
                cx,
            )
        } else if !unique_names.is_empty() {
            tr_vars(
                "chat.activityGroup.mixedList",
                &[
                    ("tools", tool_count.to_string()),
                    ("names", names_preview),
                    ("thinking", thinking_count.to_string()),
                ],
                cx,
            )
        } else {
            tr_vars(
                "chat.activityGroup.mixed",
                &[
                    ("tools", tool_count.to_string()),
                    ("thinking", thinking_count.to_string()),
                ],
                cx,
            )
        }
    } else if unique_names.len() == 1 && tool_count > 1 {
        tr_vars(
            "chat.activityGroup.toolsNamed",
            &[
                ("name", unique_names[0].to_string()),
                ("count", tool_count.to_string()),
            ],
            cx,
        )
    } else if !unique_names.is_empty() {
        tr_vars(
            "chat.activityGroup.toolsList",
            &[("count", tool_count.to_string()), ("names", names_preview)],
            cx,
        )
    } else {
        tr_vars(
            "chat.activityGroup.tools",
            &[("count", tool_count.to_string())],
            cx,
        )
    }
}

/// 压平参数文本为单行紧凑摘要，避免超长命令撑破标题行。
pub(crate) fn compact_args_preview(raw: &str) -> String {
    let single_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.chars().count() > 72 {
        let head: String = single_line.chars().take(72).collect();
        format!("{head}…")
    } else {
        single_line
    }
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::i18n::{I18nState, Locale};
    use crate::stores::types::ToolCallStatus;

    #[gpui_kit::test]
    async fn format_activity_summary_stays_running_after_tool_done_while_turn_streams(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            cx.set_global(I18nState {
                locale: Locale::ZhCn,
            });
            let sum = format_activity_summary(
                &[ActivityEntry::Tool(ActivityStep {
                    call_id: "c1".into(),
                    tool_name: "bash".into(),
                    args_summary: "ls".into(),
                    output_text: None,
                    diff: None,
                    path: None,
                    status: ToolCallStatus::Done,
                    is_error: false,
                    elapsed_ms: Some(4),
                    child_id: None,
                })],
                true,
                cx,
            );
            assert!(sum.running);
            assert!(sum.label.contains("正在进行中"), "got: {}", sum.label);
        });
    }
}
