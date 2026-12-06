//! Composer 纯提交决策核心（无 GPUI 上下文依赖，支持完整矩阵单元测试）。

use gpui_kit::component::input::Position;
use zhuye_desktop_host::services::git::WorktreeInfo;

use crate::ui::input::slash::{ParsedSlashCommand, parse_slash_command};

/// Composer 提交路由所需的全部纯输入快照。
#[derive(Debug, Clone)]
pub struct SubmitInputs<'a> {
    /// 输入框原始文本。
    pub raw_text: &'a str,
    /// 是否携带文件或图片附件。
    pub has_attachments: bool,
    /// 是否正在异步创建工作树（重入保护）。
    pub worktree_creating: bool,
    /// 勾选创建隔离工作树的意图。
    pub has_worktree_intent: bool,
    /// 当前是否已在隔离工作树目录内。
    pub in_worktree: bool,
    /// 是否已有绑定中的持久化会话。
    pub has_loaded_session: bool,
    /// 是否处于历史消息编辑重发流程，附带回退 turn ID。
    pub edit_rewind_turn: Option<&'a str>,
    /// Agent 当前是否正在执行回合。
    pub is_running: bool,
    /// 发送模式是否为 Steer（立即转向）。
    pub send_is_steer: bool,
    /// 是否存在挂起中的 Plan 审批（发送即按修订意图转向）。
    pub has_pending_plan: bool,
}

/// 纯函数算出的提交执行意图，由 UI 适配器据以派发真实副作用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitIntent {
    /// 输入为空或正在建工作树，忽略提交。
    Noop,
    /// 执行 `!cmd` 本地 Shell 指令（不发往 Agent）。
    BangShell { command: String },
    /// Worktree 勾选状态下禁止非任务斜杠指令。
    RejectWorktreeSlash,
    /// 执行无参或本地桌面斜杠指令（如 `/clear`、`/compact`、无参 `/plan`、无参 `/goal`）。
    RunLocalSlash { raw: String },
    /// 延迟创建 worktree 并切入目录后再发起首轮任务（含 `/plan` 与 `/goal` 携带正文/附件的场景）。
    CreateWorktreeThenSubmit {
        trimmed_text: String,
        source_command: Option<String>,
        enter_plan_mode: bool,
        goal_arg: Option<String>,
    },
    /// 先回退历史回合再以当前配置提交编辑后的内容。
    RewindAndSubmit {
        rewind_id: String,
        was_running: bool,
        trimmed_text: String,
        source_command: Option<String>,
        enter_plan_mode: bool,
        goal_arg: Option<String>,
    },
    /// 在当前运行回合中插话转向（Steer）并按需切换/修订计划。
    Steer {
        trimmed_text: String,
        enter_plan_mode: bool,
    },
    /// 正常发起新回合或在当前会话运行中入队。
    SubmitTask {
        trimmed_text: String,
        source_command: Option<String>,
        enter_plan_mode: bool,
        goal_arg: Option<String>,
    },
}

/// 判断当前工作区路径是否已经处在某个隔离 Git Worktree 中。
pub fn is_workspace_in_worktree(current_ws: Option<&str>, worktrees: &[WorktreeInfo]) -> bool {
    let Some(ws) = current_ws.filter(|s| !s.is_empty()) else {
        return false;
    };
    let normalized = ws.trim_end_matches(['/', '\\']);
    worktrees
        .iter()
        .any(|w| w.isolated && w.path.trim_end_matches(['/', '\\']) == normalized)
}

/// 根据全部 Composer 输入与状态纯函数推导唯一提交意图。
pub fn plan_submit(inputs: &SubmitInputs<'_>) -> SubmitIntent {
    if inputs.worktree_creating {
        return SubmitIntent::Noop;
    }
    let trimmed = inputs.raw_text.trim();
    if trimmed.is_empty() && !inputs.has_attachments {
        return SubmitIntent::Noop;
    }
    if let Some(cmd) = trimmed
        .strip_prefix('!')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return SubmitIntent::BangShell {
            command: cmd.to_string(),
        };
    }

    let should_create_worktree = inputs.has_worktree_intent
        && !inputs.in_worktree
        && !inputs.has_loaded_session
        && inputs.edit_rewind_turn.is_none();

    let parsed = parse_slash_command(trimmed);
    if should_create_worktree {
        return plan_worktree_submit(trimmed, parsed, inputs.has_attachments);
    }

    let source_command = trimmed.starts_with('/').then(|| trimmed.to_string());
    let (final_text, enter_plan_mode, goal_arg) = match parsed {
        ParsedSlashCommand::LocalOnly { .. } => {
            return SubmitIntent::RunLocalSlash {
                raw: trimmed.to_string(),
            };
        }
        ParsedSlashCommand::BarePlan if !inputs.has_attachments => {
            return SubmitIntent::RunLocalSlash {
                raw: trimmed.to_string(),
            };
        }
        ParsedSlashCommand::BarePlan => (String::new(), true, None),
        ParsedSlashCommand::PlanTask(task) => (task, true, None),
        ParsedSlashCommand::StartGoal(goal) => (goal.clone(), false, Some(goal)),
        ParsedSlashCommand::ForwardToAgent | ParsedSlashCommand::NotSlash => {
            (trimmed.to_string(), false, None)
        }
    };

    if let Some(rewind_id) = inputs.edit_rewind_turn {
        return SubmitIntent::RewindAndSubmit {
            rewind_id: rewind_id.to_string(),
            was_running: inputs.is_running,
            trimmed_text: final_text,
            source_command,
            enter_plan_mode,
            goal_arg,
        };
    }

    if inputs.is_running && (inputs.send_is_steer || inputs.has_pending_plan) {
        return SubmitIntent::Steer {
            trimmed_text: final_text,
            enter_plan_mode,
        };
    }

    SubmitIntent::SubmitTask {
        trimmed_text: final_text,
        source_command,
        enter_plan_mode,
        goal_arg,
    }
}

fn plan_worktree_submit(
    trimmed: &str,
    parsed: ParsedSlashCommand,
    has_attachments: bool,
) -> SubmitIntent {
    let source_command = trimmed.starts_with('/').then(|| trimmed.to_string());
    match parsed {
        ParsedSlashCommand::NotSlash => SubmitIntent::CreateWorktreeThenSubmit {
            trimmed_text: trimmed.to_string(),
            source_command: None,
            enter_plan_mode: false,
            goal_arg: None,
        },
        ParsedSlashCommand::PlanTask(task) => SubmitIntent::CreateWorktreeThenSubmit {
            trimmed_text: task,
            source_command,
            enter_plan_mode: true,
            goal_arg: None,
        },
        ParsedSlashCommand::BarePlan if has_attachments => SubmitIntent::CreateWorktreeThenSubmit {
            trimmed_text: String::new(),
            source_command,
            enter_plan_mode: true,
            goal_arg: None,
        },
        ParsedSlashCommand::StartGoal(goal) => SubmitIntent::CreateWorktreeThenSubmit {
            trimmed_text: goal.clone(),
            source_command,
            enter_plan_mode: false,
            goal_arg: Some(goal),
        },
        // 开启隔离工作树创建时，仅允许 `/plan` 与 `/goal` 携带正文或附件转发；其余斜杠命令一律拦截。
        _ => SubmitIntent::RejectWorktreeSlash,
    }
}

/// 计算多行文本末尾对应的 LSP 零基坐标 `(line, utf16_col)`。
pub(crate) fn end_cursor_position(text: &str) -> Position {
    let mut line = 0u32;
    let mut last = text;
    for (idx, seg) in text.split('\n').enumerate() {
        line = idx as u32;
        last = seg;
    }
    let col = last
        .strip_suffix('\r')
        .unwrap_or(last)
        .encode_utf16()
        .count() as u32;
    Position::new(line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_inputs(raw_text: &str) -> SubmitInputs<'_> {
        SubmitInputs {
            raw_text,
            has_attachments: false,
            worktree_creating: false,
            has_worktree_intent: false,
            in_worktree: false,
            has_loaded_session: false,
            edit_rewind_turn: None,
            is_running: false,
            send_is_steer: false,
            has_pending_plan: false,
        }
    }

    #[test]
    fn decision_matrix_covers_worktree_slash_attachments_rewind_bang_and_steer() {
        assert_eq!(plan_submit(&base_inputs("   ")), SubmitIntent::Noop);
        assert_eq!(
            plan_submit(&SubmitInputs {
                worktree_creating: true,
                ..base_inputs("hello")
            }),
            SubmitIntent::Noop
        );
        assert_eq!(
            plan_submit(&SubmitInputs {
                has_attachments: true,
                ..base_inputs("")
            }),
            SubmitIntent::SubmitTask {
                trimmed_text: String::new(),
                source_command: None,
                enter_plan_mode: false,
                goal_arg: None,
            }
        );
        assert_eq!(
            plan_submit(&base_inputs("! cargo check ")),
            SubmitIntent::BangShell {
                command: "cargo check".into()
            }
        );

        // Worktree 规则收紧：即使带附件，非 `/plan` / `/goal` 斜杠指令也必须被拒绝。
        for (raw, has_att, expected) in [
            ("/compact", false, SubmitIntent::RejectWorktreeSlash),
            ("/compact", true, SubmitIntent::RejectWorktreeSlash),
            ("/plan", false, SubmitIntent::RejectWorktreeSlash),
            ("/goal", false, SubmitIntent::RejectWorktreeSlash),
            ("/init", true, SubmitIntent::RejectWorktreeSlash),
            (
                "/plan",
                true,
                SubmitIntent::CreateWorktreeThenSubmit {
                    trimmed_text: String::new(),
                    source_command: Some("/plan".into()),
                    enter_plan_mode: true,
                    goal_arg: None,
                },
            ),
            (
                "/plan build app",
                false,
                SubmitIntent::CreateWorktreeThenSubmit {
                    trimmed_text: "build app".into(),
                    source_command: Some("/plan build app".into()),
                    enter_plan_mode: true,
                    goal_arg: None,
                },
            ),
            (
                "/goal finish tests",
                false,
                SubmitIntent::CreateWorktreeThenSubmit {
                    trimmed_text: "finish tests".into(),
                    source_command: Some("/goal finish tests".into()),
                    enter_plan_mode: false,
                    goal_arg: Some("finish tests".into()),
                },
            ),
            (
                "regular task",
                false,
                SubmitIntent::CreateWorktreeThenSubmit {
                    trimmed_text: "regular task".into(),
                    source_command: None,
                    enter_plan_mode: false,
                    goal_arg: None,
                },
            ),
        ] {
            let actual = plan_submit(&SubmitInputs {
                has_worktree_intent: true,
                has_attachments: has_att,
                ..base_inputs(raw)
            });
            assert_eq!(actual, expected, "case raw={raw:?}, att={has_att}");
        }

        // 编辑重发优先于 Steer 与 worktree 创建
        assert_eq!(
            plan_submit(&SubmitInputs {
                has_worktree_intent: true,
                has_attachments: true,
                edit_rewind_turn: Some("turn-1"),
                is_running: true,
                send_is_steer: true,
                ..base_inputs("/plan inspect chart")
            }),
            SubmitIntent::RewindAndSubmit {
                rewind_id: "turn-1".into(),
                was_running: true,
                trimmed_text: "inspect chart".into(),
                source_command: Some("/plan inspect chart".into()),
                enter_plan_mode: true,
                goal_arg: None,
            }
        );

        // 运行中 Steer / 挂起 Plan 修订
        assert_eq!(
            plan_submit(&SubmitInputs {
                is_running: true,
                send_is_steer: true,
                ..base_inputs("change direction")
            }),
            SubmitIntent::Steer {
                trimmed_text: "change direction".into(),
                enter_plan_mode: false,
            }
        );
        assert_eq!(
            plan_submit(&SubmitInputs {
                is_running: true,
                has_pending_plan: true,
                ..base_inputs("revise step 2")
            }),
            SubmitIntent::Steer {
                trimmed_text: "revise step 2".into(),
                enter_plan_mode: false,
            }
        );
        assert_eq!(
            plan_submit(&SubmitInputs {
                is_running: true,
                ..base_inputs("queue me")
            }),
            SubmitIntent::SubmitTask {
                trimmed_text: "queue me".into(),
                source_command: None,
                enter_plan_mode: false,
                goal_arg: None,
            }
        );
    }

    #[test]
    fn workspace_worktree_check_normalizes_trailing_separators() {
        let wts = vec![
            WorktreeInfo {
                path: "/tmp/wt/main".into(),
                branch: "main".into(),
                head: "0000000".into(),
                dirty: false,
                isolated: false,
                stranded: false,
            },
            WorktreeInfo {
                path: "/tmp/wt/iso/".into(),
                branch: "zhuye-1".into(),
                head: "1111111".into(),
                dirty: false,
                isolated: true,
                stranded: false,
            },
        ];
        assert!(!is_workspace_in_worktree(Some("/tmp/wt/main"), &wts));
        assert!(is_workspace_in_worktree(Some("/tmp/wt/iso"), &wts));
        assert!(!is_workspace_in_worktree(None, &wts));
    }
}
