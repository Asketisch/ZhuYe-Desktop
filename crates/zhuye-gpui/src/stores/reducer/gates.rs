//! 人机交互请求、错误、路由与提示词事件分组归约器（`reducer` 私有实现）。

use zhuye_protocol::event_msg::{
    ApprovalKind, ApprovalRequestEvent, AskUserInputEvent, AskUserQuestionEvent, ErrorEvent,
    McpElicitationEvent, PromptListEvent, PromptSwitchedEvent, RoutingEvent, RoutingEventKind,
    StreamErrorEvent, ToolCallBeginEvent, ToolCallEndEvent,
};
use zhuye_protocol::{ContentBlock, EVENT_ID_NONE, ToolOutput};

use super::helpers::should_toast_prompt_switched;
use super::todos::{apply_todos_from_tool_begin, apply_todos_from_tool_end};
use super::{PendingToast, ReduceEffects};
use crate::stores::turns::{append_item, complete_tool, summarize_args, summarize_tool_output};
use crate::stores::turns_question::{
    attach_question_request, begin_question_card, complete_question_card, is_ask_question_tool,
};
use crate::stores::types::{
    AgentState, PendingApproval, PendingApprovalKind, PendingAskUser, PendingElicitation,
    PendingQuestion, PromptState, RoutingSnapshot, ToastKind, ToolCallStatus, TurnItem, now_ms,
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
                });
            }
        }
        ApprovalKind::Plan { .. } => {}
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
    if complete_question_card(
        &mut state.current.turns,
        turn_id,
        &ev.call_id,
        ev.is_error,
        &ev.output,
        ev.args.as_ref(),
    ) {
        clear_finished_question_gate(state, Some("ask_user_question"), ev.is_error, &ev.output);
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
    clear_finished_question_gate(state, matched_tool.as_deref(), ev.is_error, &ev.output);
    if let Some(toast) = sandbox_network_block_toast(ev.is_error, &ev.output) {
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

pub(super) fn apply_prompt_list(state: &mut AgentState, ev: &PromptListEvent) {
    state.prompt = Some(PromptState {
        available: ev.available.clone(),
        current_spec: ev.current_spec.clone(),
        active_layers: ev.active_layers.clone(),
        selection: ev.selection.clone(),
        profile: ev.profile.clone(),
        fallback_reason: ev.fallback_reason.clone(),
        groups: ev.groups.clone(),
    });
}

pub(super) fn apply_prompt_switched(
    state: &mut AgentState,
    ev: &PromptSwitchedEvent,
    effects: &mut ReduceEffects,
) {
    let toast_needed = should_toast_prompt_switched(state.prompt.as_ref(), ev);
    let next = match state.prompt.take() {
        Some(mut prev) => {
            prev.active_layers = ev.active_layers.clone();
            prev.selection = ev.selection.clone();
            prev.profile = ev.profile.clone();
            prev.fallback_reason = ev.fallback_reason.clone();
            prev
        }
        None => PromptState {
            available: Vec::new(),
            current_spec: String::new(),
            active_layers: ev.active_layers.clone(),
            selection: ev.selection.clone(),
            profile: ev.profile.clone(),
            fallback_reason: ev.fallback_reason.clone(),
            groups: Vec::new(),
        },
    };
    state.prompt = Some(next);
    if toast_needed {
        effects.toasts.push(PendingToast::key(
            ToastKind::Info,
            "toast.promptRefreshed",
            vec![],
        ));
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

/// 当 `ask_user_question` / `ask_user` 工具调用结束或超时（未下发 `InteractionResolved`）时清理遗留阻塞弹窗。
///
/// 无关工具的 `ToolCallEnd` 不得影响挂起中的问题交互态。
fn clear_finished_question_gate(
    state: &mut AgentState,
    matched_tool: Option<&str>,
    is_error: bool,
    output: &ToolOutput,
) {
    let matches = |expected: &str, needle: &str| {
        matched_tool.is_some_and(|n| n.eq_ignore_ascii_case(expected))
            || (is_error
                && output.content.iter().any(|b| match b {
                    ContentBlock::Text { text } => text.contains(needle),
                    _ => false,
                }))
    };
    if matches("ask_user_question", "tool 'ask_user_question' timed out") {
        state.current.pending_questions.clear();
    }
    if matches("ask_user", "tool 'ask_user' timed out") {
        state.current.pending_ask_user.clear();
    }
}
