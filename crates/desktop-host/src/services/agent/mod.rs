//! 核心 agent 控制服务 —— `Submission` 提交流、中断与全部控制类 `Op` 封装。
//!
//! 同时提供面向纯 Rust 前端的强类型方法（零 JSON 往返）以及面向兼容层的
//! `serde_json::Value` 负载归一接口。

use zhuye_protocol::{
    AskUserAnswer, McpElicitationResponse, Op, PermissionMode, PlanApprovalChoice, ReviewDecision,
    SteeringPriorityMirror, Submission, UserInputItem,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 直接向后端提交强类型 `Submission`，返回 `submission.id`。
pub async fn submit_submission(agent: &MinimalAgent, submission: Submission) -> HostResult<String> {
    let id = submission.id.clone();
    agent.submit(submission).await.map_err(HostError::from)?;
    Ok(id)
}

/// 兼容 JSON 线格式提交：将附件图片中的 data-URL / base64 字符串解码成字节数组。
pub async fn submit_json(
    agent: &MinimalAgent,
    submission: serde_json::Value,
) -> HostResult<String> {
    let submission = normalize_image_data(submission)?;
    let submission: Submission = serde_json::from_value(submission).map_err(|e| HostError {
        msg: format!("invalid submission: {e}"),
    })?;
    submit_submission(agent, submission).await
}

/// 递归归一 JSON 中所有 `type: "image"` 条目的 `data` 字段。
pub fn normalize_image_data(v: serde_json::Value) -> HostResult<serde_json::Value> {
    use serde_json::Value;
    match v {
        Value::Object(mut map) => {
            if map.get("type").and_then(|t| t.as_str()) == Some("image")
                && let Some(Value::String(s)) = map.get("data")
            {
                let payload = if s.starts_with("data:") {
                    s.rsplit(',').next().unwrap_or(s)
                } else {
                    s
                };
                let bytes = base64_decode(payload).ok_or_else(|| HostError {
                    msg: "invalid base64 in image attachment".into(),
                })?;
                map.insert(
                    "data".into(),
                    Value::Array(bytes.into_iter().map(Value::from).collect()),
                );
            }
            for (_, val) in map.iter_mut() {
                let taken = std::mem::replace(val, Value::Null);
                *val = normalize_image_data(taken)?;
            }
            Ok(Value::Object(map))
        }
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                out.push(normalize_image_data(item)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other),
    }
}

pub use crate::domain::codec::{base64_decode, base64_encode};

mod turn_prep;
pub use turn_prep::{
    PreparedTurnResult, PreparedTurnSpec, prepare_and_submit_turn,
    prepare_and_submit_turn_with_result, submission_requires_full_access_network,
};

/// 中断当前主会话或指定子代理。
pub async fn interrupt(agent: &MinimalAgent, child_id: Option<String>) -> HostResult<String> {
    match child_id {
        Some(child_id) => agent
            .submit_op(Op::Interrupt {
                child_id: Some(child_id),
            })
            .await
            .map_err(HostError::from),
        None => agent.interrupt().await.map_err(HostError::from),
    }
}

/// 手动触发上下文压缩。
pub async fn compact(agent: &MinimalAgent, instructions: Option<String>) -> HostResult<String> {
    agent
        .submit_op(Op::Compact { instructions })
        .await
        .map_err(HostError::from)
}

/// 回滚会话至指定 turn（等待后端截断落盘与回退事件路由完成再返回，防止后续提交读到未截断历史）。
pub async fn rewind(agent: &MinimalAgent, to_turn_id: Option<String>) -> HostResult<String> {
    crate::state::submit::submit_op_and_wait(agent, Op::Rewind { to_turn_id })
        .await
        .map_err(HostError::from)
}

/// 关闭当前后端线程。
pub async fn shutdown(agent: &MinimalAgent) -> HostResult<String> {
    agent.submit_op(Op::Shutdown).await.map_err(HostError::from)
}

/// 回传工具审批裁决。
pub async fn tool_approval(
    agent: &MinimalAgent,
    id: String,
    decision: ReviewDecision,
) -> HostResult<String> {
    agent
        .submit_op(Op::ToolApproval { id, decision })
        .await
        .map_err(HostError::from)
}

/// 回传 hook 审批裁决。
pub async fn hook_approval(
    agent: &MinimalAgent,
    id: String,
    decision: ReviewDecision,
) -> HostResult<String> {
    agent
        .submit_op(Op::HookApproval { id, decision })
        .await
        .map_err(HostError::from)
}

/// 进入计划模式。
pub async fn enter_plan_mode(agent: &MinimalAgent, task: String) -> HostResult<String> {
    agent
        .submit_op(Op::EnterPlanMode { task })
        .await
        .map_err(HostError::from)
}

/// 退出计划模式。
pub async fn exit_plan_mode(agent: &MinimalAgent) -> HostResult<String> {
    agent
        .submit_op(Op::ExitPlanMode)
        .await
        .map_err(HostError::from)
}

/// 回传计划审批裁决，仅在宿主确认受理后登记已完结 gate id 防止重绑复活。
pub async fn plan_approval(
    agent: &MinimalAgent,
    id: String,
    choice: PlanApprovalChoice,
) -> HostResult<String> {
    let sub_id = agent
        .submit_op_and_check_error(Op::PlanApproval {
            id: id.clone(),
            choice,
        })
        .await
        .map_err(HostError::from)?;
    agent.record_resolved_plan_gate(&id);
    Ok(sub_id)
}

/// 回传向用户提问的结构化答案（强类型版）。
pub async fn ask_user_question_response_typed(
    agent: &MinimalAgent,
    id: String,
    answers: AskUserAnswer,
) -> HostResult<String> {
    agent
        .submit_op(Op::AskUserQuestionResponse { id, answers })
        .await
        .map_err(HostError::from)
}

/// 回传向用户提问的结构化答案（JSON 兼容版）。
pub async fn ask_user_question_response(
    agent: &MinimalAgent,
    id: String,
    answers: serde_json::Value,
) -> HostResult<String> {
    let answers: AskUserAnswer = serde_json::from_value(answers).map_err(|e| HostError {
        msg: format!("invalid answers: {e}"),
    })?;
    ask_user_question_response_typed(agent, id, answers).await
}

/// 回传用户输入文本响应。
pub async fn ask_user_input_response(
    agent: &MinimalAgent,
    id: String,
    text: String,
) -> HostResult<String> {
    agent
        .submit_op(Op::AskUserInputResponse { id, text })
        .await
        .map_err(HostError::from)
}

/// 回传 MCP elicitation 响应。
pub async fn mcp_elicitation_response(
    agent: &MinimalAgent,
    id: String,
    action: String,
    content: Option<serde_json::Value>,
) -> HostResult<String> {
    agent
        .submit_op(Op::McpElicitationResponse(McpElicitationResponse {
            id,
            action,
            content,
        }))
        .await
        .map_err(HostError::from)
}

/// 主动终止指定后台进程/命令任务（派发 `Op::KillBackgroundTask`）。
pub async fn kill_background_task(agent: &MinimalAgent, task_id: String) -> HostResult<String> {
    agent
        .submit_op(Op::KillBackgroundTask { task_id })
        .await
        .map_err(HostError::from)
}

/// 设置权限模式（强类型版；等待引擎切换生效以保证紧随其后的消息立即按新模式执行）。
pub async fn set_permission_mode_typed(
    agent: &MinimalAgent,
    mode: PermissionMode,
) -> HostResult<String> {
    crate::state::submit::submit_op_and_wait(agent, Op::SetPermissionMode { mode })
        .await
        .map_err(HostError::from)
}

/// 设置权限模式（字符串名称版）。
pub async fn set_permission_mode(agent: &MinimalAgent, mode: &str) -> HostResult<String> {
    let mode = parse_permission_mode(mode)?;
    set_permission_mode_typed(agent, mode).await
}

/// 将会话审批策略（询问 / 自动 / 完全访问等）固定到宿主机会话缓存与存活 `AgentThread`。
pub async fn set_approval_policy(
    agent: &MinimalAgent,
    session_id: Option<zhuye_protocol::ThreadId>,
    policy: zhuye_protocol::ApprovalPolicy,
) -> HostResult<()> {
    let target_sid = session_id.or_else(|| agent.bound_session_id());
    agent.set_pinned_approval_policy(target_sid, policy);
    Ok(())
}

/// 轮换权限模式。
pub async fn cycle_permission_mode(agent: &MinimalAgent) -> HostResult<String> {
    agent
        .submit_op(Op::CyclePermissionMode)
        .await
        .map_err(HostError::from)
}

/// 回合中途转向（强类型版）。
pub async fn steer_typed(
    agent: &MinimalAgent,
    priority: SteeringPriorityMirror,
    items: Vec<UserInputItem>,
) -> HostResult<String> {
    agent
        .submit_op(Op::Steer { priority, items })
        .await
        .map_err(HostError::from)
}

/// 回合中途转向（JSON 兼容版）。
pub async fn steer(
    agent: &MinimalAgent,
    items: serde_json::Value,
    priority: Option<&str>,
) -> HostResult<String> {
    let items = normalize_image_data(items)?;
    let items: Vec<UserInputItem> = serde_json::from_value(items).map_err(|e| HostError {
        msg: format!("invalid steer items: {e}"),
    })?;
    let priority = match priority {
        None | Some("") => SteeringPriorityMirror::default(),
        Some(p) => parse_steering_priority(p)?,
    };
    steer_typed(agent, priority, items).await
}

/// 查询子代理状态快照。
pub async fn query_subagents(agent: &MinimalAgent, child_id: Option<String>) -> HostResult<String> {
    agent
        .submit_op(Op::QuerySubagents { child_id })
        .await
        .map_err(HostError::from)
}

/// 进入目标模式（若尚未绑定真实会话，则自动新建并绑定后再进入，避免在无插件的占位线程上静默丢弃）。
pub async fn enter_goal_mode(
    agent: &MinimalAgent,
    goal: String,
    verify_command: Option<String>,
    token_budget: Option<u64>,
) -> HostResult<String> {
    if agent.foreground_remote_session().is_none() && agent.bound_session_id().is_none() {
        let tid = zhuye_protocol::ThreadId::new();
        super::sessions::bind_session(agent, tid).await?;
    }
    let id = crate::state::submit::submit_op_and_wait(
        agent,
        Op::EnterGoalMode {
            goal,
            verify_command,
            token_budget,
        },
    )
    .await
    .map_err(HostError::from)?;
    if agent.foreground_remote_session().is_none()
        && let Some(sid) = agent.bound_session_id()
    {
        crate::state::reload::goal::record_entered_goal(agent, sid);
    }
    Ok(id)
}

/// 退出目标模式。
pub async fn exit_goal_mode(agent: &MinimalAgent) -> HostResult<String> {
    let is_remote = agent.foreground_remote_session().is_some();
    let sid = agent.bound_session_id();
    let id = crate::state::submit::submit_op_and_wait(agent, Op::ExitGoalMode)
        .await
        .map_err(HostError::from)?;
    if !is_remote && let Some(sid) = sid {
        crate::state::reload::goal::record_exited_goal(agent, sid, "UserExit", None);
    }
    Ok(id)
}

/// 恢复此前因模型报错/切模型/中断停下的 Goal（本地会话原地保留历史轮次与 token，远端会话回退重新进入）。
pub async fn resume_goal(
    agent: &MinimalAgent,
    mut state: zhuye_protocol::GoalState,
) -> HostResult<Option<zhuye_protocol::GoalState>> {
    if state.status == zhuye_protocol::GoalStatus::BudgetLimited
        && state
            .token_budget
            .is_some_and(|budget| state.tokens_used >= budget)
    {
        // 若此前因触达预算上限而停下且用户仍直接点击恢复，则解除旧上限以避免恢复后首轮即再次触发熔断。
        state.token_budget = None;
    }
    if agent.foreground_remote_session().is_some() {
        agent
            .submit_op(Op::EnterGoalMode {
                goal: state.goal.clone(),
                verify_command: state.verify_command.clone(),
                token_budget: state.token_budget,
            })
            .await
            .map_err(HostError::from)?;
        return Ok(Some(state));
    }
    let sid = agent.bound_session_id().ok_or_else(|| HostError {
        msg: "no active session bound for goal recovery".into(),
    })?;
    crate::state::plugins::reload_goal_mode_plugin(agent, state, true)
        .await
        .map_err(HostError::from)?;
    crate::state::reload::goal::record_entered_goal(agent, sid);
    Ok(goal_snapshot(agent))
}

/// 显式放弃当前会话可恢复的 Goal 断点（标记 `resumable = false`，防止遗留 rollout 再次触发提示）。
pub async fn dismiss_recoverable_goal(
    agent: &MinimalAgent,
    id: zhuye_protocol::ThreadId,
    fallback_state: Option<zhuye_protocol::GoalState>,
) -> HostResult<()> {
    crate::state::reload::goal::record_exited_goal(agent, id, "Dismissed", fallback_state);
    Ok(())
}

/// 直读当前目标模式状态快照。
pub fn goal_snapshot(agent: &MinimalAgent) -> Option<zhuye_protocol::GoalState> {
    let thread = agent.current_thread();
    thread.as_ref().and_then(|t| t.goal_snapshot())
}

/// 字符串 → `PermissionMode`。
pub fn parse_permission_mode(s: &str) -> HostResult<PermissionMode> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "auto" => PermissionMode::Auto,
        "prompt" => PermissionMode::Prompt,
        "deny" => PermissionMode::Deny,
        "plan" => PermissionMode::Plan,
        "accept_edits" => PermissionMode::AcceptEdits,
        "bubble" => PermissionMode::Bubble,
        "bypass" => PermissionMode::Bypass,
        other => {
            return Err(HostError {
                msg: format!(
                    "invalid permission mode '{other}'; expected auto|prompt|deny|plan|accept_edits|bubble|bypass"
                ),
            });
        }
    })
}

/// 字符串 → `SteeringPriorityMirror`。
pub fn parse_steering_priority(s: &str) -> HostResult<SteeringPriorityMirror> {
    Ok(match s.to_ascii_lowercase().as_str() {
        "now" => SteeringPriorityMirror::Now,
        "attachment" => SteeringPriorityMirror::Attachment,
        other => {
            return Err(HostError {
                msg: format!("invalid steering priority '{other}'; expected now|attachment"),
            });
        }
    })
}

/// `PermissionMode` → wire snake_case 字符串。
pub fn permission_mode_str(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Auto => "auto",
        PermissionMode::Prompt => "prompt",
        PermissionMode::Deny => "deny",
        PermissionMode::Plan => "plan",
        PermissionMode::AcceptEdits => "accept_edits",
        PermissionMode::Bubble => "bubble",
        PermissionMode::Bypass => "bypass",
    }
}

#[cfg(test)]
mod tests;
