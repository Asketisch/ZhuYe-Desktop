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

/// 小型 base64 编码器（供图片附件读取、媒体模块共同复用）。
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        let idx0 = ((triple >> 18) & 0x3F) as usize;
        let idx1 = ((triple >> 12) & 0x3F) as usize;
        let idx2 = ((triple >> 6) & 0x3F) as usize;
        let idx3 = (triple & 0x3F) as usize;
        out.push(ALPHABET[idx0] as char);
        out.push(ALPHABET[idx1] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[idx2] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[idx3] as char
        } else {
            '='
        });
    }
    out
}

/// 小型 base64 解码器（供图片附件、文件上传共同复用）。
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut rev = [255u8; 256];
    for (i, &c) in ALPHABET.iter().enumerate() {
        rev[c as usize] = i as u8;
    }
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    for ch in input.bytes() {
        if ch == b'=' || ch == b'\n' || ch == b'\r' {
            continue;
        }
        let v = rev[ch as usize];
        if v == 255 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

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

/// 回滚会话至指定 turn。
pub async fn rewind(agent: &MinimalAgent, to_turn_id: Option<String>) -> HostResult<String> {
    agent
        .submit_op(Op::Rewind { to_turn_id })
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

/// 回传计划审批裁决，并登记已完结 gate id 防止重绑复活。
pub async fn plan_approval(
    agent: &MinimalAgent,
    id: String,
    choice: PlanApprovalChoice,
) -> HostResult<String> {
    let sub_id = agent
        .submit_op(Op::PlanApproval {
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

/// 设置权限模式（强类型版）。
pub async fn set_permission_mode_typed(
    agent: &MinimalAgent,
    mode: PermissionMode,
) -> HostResult<String> {
    agent
        .submit_op(Op::SetPermissionMode { mode })
        .await
        .map_err(HostError::from)
}

/// 设置权限模式（字符串名称版）。
pub async fn set_permission_mode(agent: &MinimalAgent, mode: &str) -> HostResult<String> {
    let mode = parse_permission_mode(mode)?;
    set_permission_mode_typed(agent, mode).await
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

/// 进入目标模式。
pub async fn enter_goal_mode(
    agent: &MinimalAgent,
    goal: String,
    verify_command: Option<String>,
    token_budget: Option<u64>,
) -> HostResult<String> {
    agent
        .submit_op(Op::EnterGoalMode {
            goal,
            verify_command,
            token_budget,
        })
        .await
        .map_err(HostError::from)
}

/// 退出目标模式。
pub async fn exit_goal_mode(agent: &MinimalAgent) -> HostResult<String> {
    agent
        .submit_op(Op::ExitGoalMode)
        .await
        .map_err(HostError::from)
}

/// 直读当前目标模式状态快照。
pub fn goal_snapshot(agent: &MinimalAgent) -> Option<zhuye_goal::GoalState> {
    let thread = agent.inner.thread.lock().clone();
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
