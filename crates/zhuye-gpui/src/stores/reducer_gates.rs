//! 人机交互请求、错误、路由与提示词事件分组归约器（自 `reducer.rs` 拆出守 ≤500 行预算）。

use zhuye_protocol::EVENT_ID_NONE;
use zhuye_protocol::event_msg::{
    ApprovalKind, ApprovalRequestEvent, AskUserInputEvent, AskUserQuestionEvent, ErrorEvent,
    McpElicitationEvent, PromptListEvent, PromptSwitchedEvent, RoutingEvent, RoutingEventKind,
    StreamErrorEvent,
};

use crate::stores::reducer::{PendingToast, ReduceEffects};
use crate::stores::reducer_helpers::should_toast_prompt_switched;
use crate::stores::turns::{append_item, summarize_args};
use crate::stores::types::{
    AgentState, PendingApproval, PendingApprovalKind, PendingAskUser, PendingElicitation,
    PendingQuestion, PromptState, RoutingSnapshot, ToastKind, TurnItem, now_ms,
};

pub fn apply_approval_request(state: &mut AgentState, ev: &ApprovalRequestEvent) {
    match &ev.kind {
        ApprovalKind::Tool { tool_name, args } => {
            if !state
                .pending_approvals
                .iter()
                .any(|a| a.id == ev.request_id)
            {
                state.pending_approvals.push(PendingApproval {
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
                .pending_approvals
                .iter()
                .any(|a| a.id == ev.request_id)
            {
                state.pending_approvals.push(PendingApproval {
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

pub fn apply_ask_user_question(state: &mut AgentState, ev: &AskUserQuestionEvent) {
    if !state
        .pending_questions
        .iter()
        .any(|q| q.id == ev.request_id)
    {
        state.pending_questions.push(PendingQuestion {
            id: ev.request_id.clone(),
            questions: ev.questions.clone(),
        });
    }
}

pub fn apply_ask_user_input(state: &mut AgentState, ev: &AskUserInputEvent) {
    if !state.pending_ask_user.iter().any(|u| u.id == ev.request_id) {
        state.pending_ask_user.push(PendingAskUser {
            id: ev.request_id.clone(),
            prompt: ev.prompt.clone(),
            secret: ev.secret.unwrap_or(false),
            placeholder: ev.placeholder.clone(),
        });
    }
}

pub fn apply_mcp_elicitation(state: &mut AgentState, ev: &McpElicitationEvent) {
    if !state
        .pending_elicitations
        .iter()
        .any(|e| e.id == ev.request_id)
    {
        state.pending_elicitations.push(PendingElicitation {
            id: ev.request_id.clone(),
            server: ev.server.clone(),
            message: ev.message.clone(),
            kind: ev.kind.clone(),
        });
    }
}

pub fn apply_error_event(
    state: &mut AgentState,
    event_id: &str,
    ev: &ErrorEvent,
    effects: &mut ReduceEffects,
) {
    state.last_error = Some(ev.message.clone());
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
            &mut state.turns,
            event_id,
            TurnItem::Error {
                code: ev.code.clone(),
                message: ev.message.clone(),
            },
        );
    }
}

pub fn apply_stream_error(
    state: &mut AgentState,
    ev: &StreamErrorEvent,
    effects: &mut ReduceEffects,
) {
    state.last_stream_error = ev.tried.clone();
    effects.toasts.push(PendingToast::raw(
        ToastKind::Warn,
        format!("[{}] {} (retry {}ms)", ev.code, ev.message, ev.retry_in_ms),
    ));
}

pub fn apply_routing_event(state: &mut AgentState, ev: &RoutingEvent, effects: &mut ReduceEffects) {
    state.last_routing = Some(RoutingSnapshot {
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

pub fn apply_prompt_list(state: &mut AgentState, ev: &PromptListEvent) {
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

pub fn apply_prompt_switched(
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
