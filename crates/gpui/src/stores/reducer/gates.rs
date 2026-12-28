//! 人机交互请求、错误、路由与提示词事件分组归约器（`reducer` 私有实现）。

use zhuye_protocol::event_msg::{
    ApprovalKind, ApprovalRequestEvent, AskUserInputEvent, AskUserQuestionEvent, ErrorEvent,
    McpElicitationEvent, RoutingEvent, RoutingEventKind, StreamErrorEvent, ToolCallBeginEvent,
    ToolCallEndEvent,
};
use zhuye_protocol::{ContentBlock, EVENT_ID_NONE, ToolOutput};

use super::todos::{apply_todos_from_tool_begin, apply_todos_from_tool_end};
use super::{PendingToast, ReduceEffects};
use crate::stores::turns::{append_item, complete_tool, summarize_args, summarize_tool_output};
use crate::stores::turns_question::{
    attach_question_request, begin_question_card, complete_question_card, is_ask_question_tool,
};
use crate::stores::types::{
    AgentState, PendingApproval, PendingApprovalKind, PendingAskUser, PendingElicitation,
    PendingQuestion, RoutingSnapshot, ToastKind, ToolCallStatus, TurnItem, now_ms,
};

pub(super) fn apply_approval_request(state: &mut AgentState, ev: &ApprovalRequestEvent) {
    match &ev.kind {
        ApprovalKind::Tool { tool_name, args } => {
            if !state
                .current
                .pending_approvals
                .iter()
                .any(|a| a.id == ev.request_id)
            {
                state.current.pending_approvals.push(PendingApproval {
                    id: ev.request_id.clone(),
                    kind: PendingApprovalKind::Tool,
                    title: tool_name.clone(),
                    preview: summarize_args(args, Some(tool_name)),
                    args: Some(args.clone()),
                    risk: ev.risk,
                    source_role: ev.source_role.clone(),
                    source_session_id: ev.source_session_id.clone(),
                });
            }
        }
        ApprovalKind::Hook {
            hook_name,
            decision_preview,
        } => {
            if !state
                .current
                .pending_approvals
                .iter()
                .any(|a| a.id == ev.request_id)
            {
                state.current.pending_approvals.push(PendingApproval {
                    id: ev.request_id.clone(),
                    kind: PendingApprovalKind::Hook,
                    title: hook_name.clone(),
                    preview: decision_preview.clone(),
                    args: None,
                    risk: ev.risk,
                    source_role: ev.source_role.clone(),
                    source_session_id: ev.source_session_id.clone(),
                });
            }
        }
        ApprovalKind::Plan { plan_id, summary } => {
            let pid = plan_id.to_string();
            if state
                .current
                .pending_plan
                .as_ref()
                .is_none_or(|p| p.id != ev.request_id)
            {
                let content = if !summary.is_empty() {
                    summary.clone()
                } else {
                    format!("计划审批请求 ({pid})")
                };
                state.current.pending_plan = Some(crate::stores::types::PendingPlan {
                    id: ev.request_id.clone(),
                    kind: crate::stores::types::PendingPlanKind::Ready,
                    content,
                    path: None,
                });
            }
        }
    }
}

pub(super) fn apply_ask_user_question(
    state: &mut AgentState,
    turn_id: &str,
    ev: &AskUserQuestionEvent,
) {
    if !state
        .current
        .pending_questions
        .iter()
        .any(|q| q.id == ev.request_id)
    {
        state.current.pending_questions.push(PendingQuestion {
            id: ev.request_id.clone(),
            questions: ev.questions.clone(),
        });
    }
    attach_question_request(
        &mut state.current.turns,
        turn_id,
        &ev.request_id,
        &ev.questions,
    );
}

/// 归约工具调用开始事件；`ask_user_question` 写入一级只读问题选项卡而非折叠工具条目。
pub(super) fn apply_tool_call_begin(
    state: &mut AgentState,
    turn_id: &str,
    ev: &ToolCallBeginEvent,
) {
    if is_ask_question_tool(&ev.tool_name) {
        begin_question_card(&mut state.current.turns, turn_id, &ev.call_id, &ev.args);
        return;
    }
    let args_summary = summarize_args(&ev.args, Some(&ev.tool_name));
    apply_todos_from_tool_begin(state, &ev.tool_name, &ev.args);
    append_item(
        &mut state.current.turns,
        turn_id,
        TurnItem::ToolCall {
            tool_name: ev.tool_name.clone(),
            args_summary,
            call_id: ev.call_id.clone(),
            status: ToolCallStatus::Running,
            child_id: ev.child_id.clone(),
            args_stream: None,
            output_stream: None,
        },
    );
}

/// 归约工具调用完成事件；`ask_user_question` 直接定型问题选项卡并清理阻塞门。
pub(super) fn apply_tool_call_end(
    state: &mut AgentState,
    turn_id: &str,
    ev: &ToolCallEndEvent,
    effects: &mut ReduceEffects,
) {
    let matched_req_id = find_question_request_id(&state.current.turns, &ev.call_id);
    if complete_question_card(
        &mut state.current.turns,
        turn_id,
        &ev.call_id,
        ev.is_error,
        &ev.output,
        ev.args.as_ref(),
    ) {
        clear_finished_question_gate(
            state,
            Some("ask_user_question"),
            &ev.call_id,
            matched_req_id.as_deref(),
            ev.is_error,
            &ev.output,
        );
        return;
    }
    let summary = summarize_tool_output(&ev.output);
    if let (Some(path), Some(diff)) = (summary.path, summary.diff) {
        effects.recorded_diff = Some((path, diff));
    }
    let matched_tool = complete_tool(
        &mut state.current.turns,
        turn_id,
        &ev.call_id,
        ev.is_error,
        &ev.output,
        ev.args.as_ref(),
        ev.child_id.clone(),
    );
    apply_todos_from_tool_end(
        state,
        matched_tool.as_deref(),
        ev.is_error,
        &ev.output,
        ev.args.as_ref(),
    );
    clear_finished_question_gate(
        state,
        matched_tool.as_deref(),
        &ev.call_id,
        matched_req_id.as_deref(),
        ev.is_error,
        &ev.output,
    );
    if let Some(toast) = sandbox_network_block_toast(ev.is_error, &ev.output) {
        effects.toasts.push(toast);
    }
    if let Some(toast) = sandbox_git_block_toast(ev.is_error, &ev.output) {
        effects.toasts.push(toast);
    }
}

pub(super) fn apply_ask_user_input(state: &mut AgentState, ev: &AskUserInputEvent) {
    if !state
        .current
        .pending_ask_user
        .iter()
        .any(|u| u.id == ev.request_id)
    {
        state.current.pending_ask_user.push(PendingAskUser {
            id: ev.request_id.clone(),
            prompt: ev.prompt.clone(),
            secret: ev.secret.unwrap_or(false),
            placeholder: ev.placeholder.clone(),
        });
    }
}

pub(super) fn apply_mcp_elicitation(state: &mut AgentState, ev: &McpElicitationEvent) {
    if !state
        .current
        .pending_elicitations
        .iter()
        .any(|e| e.id == ev.request_id)
    {
        state.current.pending_elicitations.push(PendingElicitation {
            id: ev.request_id.clone(),
            server: ev.server.clone(),
            message: ev.message.clone(),
            kind: ev.kind.clone(),
        });
    }
}

pub(super) fn apply_error_event(
    state: &mut AgentState,
    event_id: &str,
    ev: &ErrorEvent,
    effects: &mut ReduceEffects,
) {
    state.current.last_error = Some(ev.message.clone());
    effects.toasts.push(PendingToast::raw(
        ToastKind::Error,
        format!("[{}] {}", ev.code, ev.message),
    ));
    effects.error_failover_check = Some((ev.code.clone(), ev.message.clone(), ev.details.clone()));
    if ev.code == "PROMPT_PROFILE_NOT_FOUND" {
        effects.clear_stale_prompt_selection = true;
    }
    if ev.code == "remote_ssh_disconnected" {
        state.current.remote_status_rev = state.current.remote_status_rev.wrapping_add(1);
    }
    if !event_id.is_empty() && event_id != EVENT_ID_NONE {
        append_item(
            &mut state.current.turns,
            event_id,
            TurnItem::Error {
                code: ev.code.clone(),
                message: ev.message.clone(),
            },
        );
    }
}

pub(super) fn apply_stream_error(
    state: &mut AgentState,
    ev: &StreamErrorEvent,
    effects: &mut ReduceEffects,
) {
    state.current.last_stream_error = ev.tried.clone();
    effects.toasts.push(PendingToast::raw(
        ToastKind::Warn,
        format!("[{}] {} (retry {}ms)", ev.code, ev.message, ev.retry_in_ms),
    ));
}

pub(super) fn apply_routing_event(
    state: &mut AgentState,
    ev: &RoutingEvent,
    effects: &mut ReduceEffects,
) {
    state.current.last_routing = Some(RoutingSnapshot {
        kind: ev.kind,
        role: ev.role.clone(),
        from_credential: ev.from_credential.clone(),
        to_credential: ev.to_credential.clone(),
        reason: ev.reason.clone(),
        cooldown_until_ms: ev.cooldown_until_ms,
        at: now_ms(),
    });
    if matches!(
        ev.kind,
        RoutingEventKind::GroupDrained | RoutingEventKind::SpecFallback
    ) {
        effects.routing_failover = Some(ev.clone());
    }
}

/// 当命令因 OS 沙箱 `local_only` / `blocked_sockets` 禁出站网络失败时生成可操作提示。
fn sandbox_network_block_toast(is_error: bool, output: &ToolOutput) -> Option<PendingToast> {
    if !is_error {
        return None;
    }
    let restricted = matches!(
        output
            .metadata
            .get("network_restriction")
            .and_then(|v| v.as_str()),
        Some("local_only" | "blocked_sockets")
    );
    if !restricted {
        return None;
    }
    let exit_7 = output.metadata.get("exit_code").and_then(|v| v.as_i64()) == Some(7);
    let net_err = exit_7
        || output.content.iter().any(|b| match b {
            ContentBlock::Text { text } => {
                let t = text.trim();
                t == "000"
                    || text.contains("EPERM")
                    || text.contains("Operation not permitted")
                    || text.contains("Failed to connect")
                    || text.contains("Could not resolve")
            }
            _ => false,
        });
    net_err.then(|| PendingToast::key(ToastKind::Warn, "sandbox.netBlockedHint", vec![]))
}

/// 当工具因 OS 沙箱或路径沙箱拒绝写入 `.git` 目录失败时生成可操作提示。
fn sandbox_git_block_toast(is_error: bool, output: &ToolOutput) -> Option<PendingToast> {
    if !is_error {
        return None;
    }
    let has_git_enforced = output
        .metadata
        .get("path_protection")
        .and_then(|p| p.get("enforced"))
        .and_then(|arr| arr.as_array())
        .is_some_and(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .any(|path| path == ".git" || path.ends_with("/.git") || path.ends_with("\\.git"))
        });
    let text_hits_git_block = output.content.iter().any(|b| match b {
        ContentBlock::Text { text } => {
            text.contains("拒绝写入工作区元数据目录 .git")
                || (has_git_enforced
                    && (text.contains(".git")
                        || text.contains("index.lock")
                        || text.contains("FETCH_HEAD"))
                    && (text.contains("Operation not permitted")
                        || text.contains("EPERM")
                        || text.contains("Permission denied")
                        || text.contains("Read-only file system")))
        }
        _ => false,
    });
    text_hits_git_block
        .then(|| PendingToast::key(ToastKind::Warn, "sandbox.gitBlockedHint", vec![]))
}

fn find_question_request_id(
    turns: &[crate::stores::types::Turn],
    target_call_id: &str,
) -> Option<String> {
    if target_call_id.is_empty() {
        return None;
    }
    for turn in turns.iter().rev() {
        for item in turn.items.iter().rev() {
            if let TurnItem::QuestionCard {
                call_id,
                request_id,
                ..
            } = item
                && call_id == target_call_id
            {
                return request_id.clone();
            }
        }
    }
    None
}

fn remove_matching_pending<T>(
    items: &mut Vec<T>,
    get_id: impl Fn(&T) -> &str,
    req_id: Option<&str>,
    meta_req_id: Option<&str>,
    call_id: &str,
) {
    let before = items.len();
    items.retain(|it| {
        let id = get_id(it);
        let hit_req = req_id.is_some_and(|r| !r.is_empty() && id == r);
        let hit_meta = meta_req_id.is_some_and(|r| !r.is_empty() && id == r);
        let hit_call = !call_id.is_empty() && id == call_id;
        !(hit_req || hit_meta || hit_call)
    });
    // 仅当缺少显式 request_id（req_id 与 meta_req_id 均为空）且只剩唯一挂起项时兜底清空：
    // 工具 call_id 与 request_id 不属同一命名空间，不能因 call_id 非空而阻塞超时恢复；
    // 若传入了未命中的显式 request_id 说明属于其他请求，不得误伤当前提问。
    if items.len() == before
        && items.len() == 1
        && req_id.is_none_or(str::is_empty)
        && meta_req_id.is_none_or(str::is_empty)
    {
        items.clear();
    }
}

/// 当 `ask_user_question` / `ask_user` 工具调用结束或超时（未下发 `InteractionResolved`）时清理对应阻塞弹窗。
///
/// 无关工具的 `ToolCallEnd` 不得影响挂起中的问题交互态。
fn clear_finished_question_gate(
    state: &mut AgentState,
    matched_tool: Option<&str>,
    call_id: &str,
    matched_req_id: Option<&str>,
    is_error: bool,
    output: &ToolOutput,
) {
    let meta_req_id = output.metadata.get("request_id").and_then(|v| v.as_str());
    let matches = |expected: &str, needle: &str| {
        // 修复原因/依据：防止其他工具的报错文本偶然包含超时字样而误关闭挂起中的提问卡片。
        matched_tool.is_some_and(|n| n.eq_ignore_ascii_case(expected))
            || (is_error
                && matched_tool.is_none_or(|n| n.eq_ignore_ascii_case(expected))
                && output.content.iter().any(|b| match b {
                    ContentBlock::Text { text } => text.contains(needle),
                    _ => false,
                }))
    };
    if matches("ask_user_question", "tool 'ask_user_question' timed out") {
        remove_matching_pending(
            &mut state.current.pending_questions,
            |q| q.id.as_str(),
            matched_req_id,
            meta_req_id,
            call_id,
        );
    }
    if matches("ask_user", "tool 'ask_user' timed out") {
        remove_matching_pending(
            &mut state.current.pending_ask_user,
            |u| u.id.as_str(),
            matched_req_id,
            meta_req_id,
            call_id,
        );
    }
}

#[cfg(test)]
#[path = "gates_tests.rs"]
mod tests;
