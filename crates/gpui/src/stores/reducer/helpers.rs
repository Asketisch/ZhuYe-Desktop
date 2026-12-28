//! Reducer 领域分组纯函数（`reducer` 私有实现）。

use zhuye_protocol::event_msg::{
    CollabFinishedEvent, CollabMessageEvent, CollabStartedEvent, ContextCompactedEvent,
    ContextCompactedStrategy, InteractionResolvedEvent, LspServerFailedEvent,
    LspServerStartedEvent, McpServerFailedEvent, McpServerStartedEvent, PlanApprovedEvent,
    PlanDraftUpdatedEvent, PlanReadyEvent, PlanRejectedEvent, PlanRequestEvent, PlanStepEvent,
    SubagentProgressEvent, SubagentProgressKind, TokenCountEvent, TokenUsage,
};

use super::todos::sync_plan_steps_from_markdown;
use crate::stores::turns::{append_item, ensure_turn_idx};
use crate::stores::types::{
    AgentState, CollabMessageEntry, CollabSession, CollabSessionStatus, CompactionRecord,
    LspServerEntry, McpServerEntry, PendingPlan, PendingPlanKind, PlanDocState, PlanDocStatus,
    PlanDraftState, PlanStepState, ServerRuntimeStatus, TokenSnapshot, TokenState, TurnItem,
    now_ms,
};

/// 更新 token 统计，并区分回合累计（`turn_total = true`）与单次模型调用。
pub(super) fn apply_token_count(
    state: &mut AgentState,
    ev: &TokenCountEvent,
    auto_compact_candidate: &mut Option<(u32, Option<String>, Option<u32>)>,
) {
    // 兼容未折叠分段的网关用量：保证 `input_tokens >= cached + cache_write`。
    let usage = TokenUsage {
        input_tokens: ev.input_tokens,
        output_tokens: ev.output_tokens,
        cached_tokens: ev.cached_tokens,
        cache_write_tokens: ev.cache_write_tokens,
        total_tokens: ev.total_tokens,
    }
    .repair_unfolded_cache_segments();
    let snap = TokenSnapshot {
        input: usage.input_tokens,
        output: usage.output_tokens,
        cached: usage.cached_tokens,
        cache_write: usage.cache_write_tokens,
        total: usage.total_tokens,
        cost_usd: ev.cost_usd,
    };

    if ev.turn_total {
        if let Some(existing) = state.current.tokens.as_mut() {
            existing.turn = snap;
        } else {
            state.current.tokens = Some(TokenState {
                turn: snap,
                ..TokenState::default()
            });
        }
        return;
    }

    let tokens = state.current.tokens.get_or_insert_with(TokenState::default);
    tokens.turn = snap;
    tokens.session_total = tokens
        .session_total
        .saturating_add(u64::from(usage.total_tokens));
    if let Some(cost) = ev.cost_usd {
        tokens.session_cost += cost;
        tokens.has_priced_call = true;
    }
    tokens.last_call_input = usage.input_tokens;
    tokens.last_call_cached = Some(usage.cached_tokens);
    tokens.last_call_cache_write = Some(usage.cache_write_tokens);
    if usage.input_tokens > 0 || usage.total_tokens > 0 {
        let seq = tokens.history.last().map_or(1, |p| p.seq + 1);
        tokens.history.push(crate::stores::types::TokenPoint {
            seq,
            input: usage.input_tokens,
            cached: usage.cached_tokens,
            at: now_ms(),
        });
        if tokens.history.len() > 240 {
            let excess = tokens.history.len() - 240;
            tokens.history.drain(0..excess);
        }
    }
    if ev.provider.is_some() {
        tokens.last_provider = ev.provider.clone();
    }
    if ev.credential_label.is_some() {
        tokens.last_credential = ev.credential_label.clone();
    }
    if ev.model.is_some() {
        tokens.last_model = ev.model.clone();
    }

    let model_key = ev
        .model
        .clone()
        .or_else(|| state.current.session.as_ref().map(|s| s.model.clone()))
        .unwrap_or_else(|| "unknown".to_string());
    let bucket = tokens.by_model.entry(model_key).or_default();
    bucket.input = bucket.input.saturating_add(u64::from(usage.input_tokens));
    bucket.output = bucket.output.saturating_add(u64::from(usage.output_tokens));
    bucket.cached = bucket.cached.saturating_add(u64::from(usage.cached_tokens));
    bucket.cache_write = bucket
        .cache_write
        .saturating_add(u64::from(usage.cache_write_tokens));
    bucket.total = bucket.total.saturating_add(u64::from(usage.total_tokens));
    if let Some(cost) = ev.cost_usd {
        bucket.cost_usd += cost;
        bucket.has_priced_call = true;
    }
    bucket.calls = bucket.calls.saturating_add(1);

    *auto_compact_candidate = Some((
        usage.input_tokens,
        ev.model.clone().or_else(|| tokens.last_model.clone()),
        state.current.context_window_size,
    ));
}

/// 清理当前回合结束/中止后的挂起交互。
pub(in crate::stores) fn clear_turn_pending_interactions(state: &mut AgentState) {
    state.current.pending_approvals.clear();
    state.current.pending_questions.clear();
    state.current.pending_ask_user.clear();
    state.current.pending_elicitations.clear();
    state.current.pending_plan = None;
}

/// 按 `request_id` 清理单一挂起交互。
pub(super) fn apply_interaction_resolved(state: &mut AgentState, ev: &InteractionResolvedEvent) {
    let id = &ev.request_id;
    state.current.pending_approvals.retain(|a| &a.id != id);
    state.current.pending_questions.retain(|q| &q.id != id);
    state.current.pending_ask_user.retain(|u| &u.id != id);
    state.current.pending_elicitations.retain(|e| &e.id != id);
    if state
        .current
        .pending_plan
        .as_ref()
        .is_some_and(|p| &p.id == id)
    {
        state.current.pending_plan = None;
    }
    if matches!(
        ev.kind,
        zhuye_protocol::event_msg::InteractionKind::Question
    ) {
        crate::stores::turns_question::resolve_question_by_outcome(
            &mut state.current.turns,
            id,
            ev.outcome,
        );
    }
}

/// 处理子代理中间进度（同时更新侧栏 feed 与主对话时间线）。
pub(super) fn apply_subagent_progress(
    state: &mut AgentState,
    turn_id: &str,
    ev: &SubagentProgressEvent,
) {
    state
        .current
        .subagents
        .feed
        .push(crate::stores::types::SubagentFeedEntry {
            child_id: ev.child_id.clone(),
            role: ev.role.clone(),
            text: ev.text.clone(),
            at: now_ms(),
        });
    if state.current.subagents.feed.len() > 200 {
        let excess = state.current.subagents.feed.len() - 200;
        state.current.subagents.feed.drain(0..excess);
    }

    match ev.kind {
        SubagentProgressKind::Message => {
            append_item(
                &mut state.current.turns,
                turn_id,
                TurnItem::SubagentMessage {
                    child_id: ev.child_id.clone(),
                    role: ev.role.clone(),
                    text: ev.text.clone(),
                },
            );
        }
        SubagentProgressKind::ToolBegin => {
            append_item(
                &mut state.current.turns,
                turn_id,
                TurnItem::SubagentTool {
                    child_id: ev.child_id.clone(),
                    role: ev.role.clone(),
                    tool_name: ev.text.clone(),
                    call_id: ev.call_id.clone(),
                    done: false,
                    is_error: false,
                },
            );
        }
        SubagentProgressKind::ToolEnd => {
            let is_err = ev.text.ends_with(" (failed)");
            if let Some(turn) = state.current.turns.iter_mut().find(|t| t.id == turn_id) {
                for item in turn.items.iter_mut().rev() {
                    if let TurnItem::SubagentTool {
                        child_id,
                        call_id,
                        done,
                        is_error,
                        ..
                    } = item
                        && child_id == &ev.child_id
                        && (ev.call_id.is_none() || call_id == &ev.call_id)
                        && !*done
                    {
                        *done = true;
                        *is_error = is_err;
                        return;
                    }
                }
            }
            append_item(
                &mut state.current.turns,
                turn_id,
                TurnItem::SubagentTool {
                    child_id: ev.child_id.clone(),
                    role: ev.role.clone(),
                    tool_name: ev.text.clone(),
                    call_id: ev.call_id.clone(),
                    done: true,
                    is_error: is_err,
                },
            );
        }
    }
}

/// 处理上下文压缩结果。
pub(super) fn apply_context_compacted(
    state: &mut AgentState,
    turn_id: &str,
    ev: &ContextCompactedEvent,
) {
    if ev.strategy == ContextCompactedStrategy::Noop {
        return;
    }
    let saved = u64::from(ev.before_tokens.saturating_sub(ev.after_tokens));
    state.current.compactions.count += 1;
    state.current.compactions.removed_messages += ev.removed_messages;
    state.current.compactions.tokens_saved += saved;
    let label = format!("{:?}: {} msgs", ev.strategy, ev.removed_messages);
    state.current.compactions.last = Some(label);
    const MAX_COMPACTION_RECORDS: usize = 64;
    if state.current.compactions.records.len() >= MAX_COMPACTION_RECORDS {
        let drop_n = state.current.compactions.records.len() + 1 - MAX_COMPACTION_RECORDS;
        state.current.compactions.records.drain(0..drop_n);
    }
    state.current.compactions.records.push(CompactionRecord {
        strategy: ev.strategy,
        removed_messages: ev.removed_messages,
        before_tokens: ev.before_tokens,
        after_tokens: ev.after_tokens,
        at: now_ms(),
    });
    if !turn_id.is_empty() {
        append_item(
            &mut state.current.turns,
            turn_id,
            TurnItem::CompactionBanner {
                strategy: ev.strategy,
                removed_messages: ev.removed_messages,
                before_tokens: ev.before_tokens,
                after_tokens: ev.after_tokens,
            },
        );
    }
}

const MAX_COLLAB_SESSIONS: usize = 50;
const MAX_COLLAB_MESSAGES: usize = 500;

/// 处理协作讨论生命周期三事件。
pub(super) fn apply_collab_started(state: &mut AgentState, ev: &CollabStartedEvent) {
    state.collab_sessions.retain(|c| c.id != ev.id);
    state.collab_sessions.push(CollabSession {
        id: ev.id.clone(),
        mode: ev.mode.clone(),
        participants: ev.participants.clone(),
        messages: Vec::new(),
        status: CollabSessionStatus::Running,
        outcome: None,
        rounds: None,
    });
    if state.collab_sessions.len() > MAX_COLLAB_SESSIONS {
        let excess = state.collab_sessions.len() - MAX_COLLAB_SESSIONS;
        state.collab_sessions.drain(0..excess);
    }
}

pub(super) fn apply_collab_message(state: &mut AgentState, ev: &CollabMessageEvent) {
    if let Some(session) = state.collab_sessions.iter_mut().find(|c| c.id == ev.id) {
        session.messages.push(CollabMessageEntry {
            from: ev.from.clone(),
            kind: ev.kind.clone(),
            content: ev.content.clone(),
            round: ev.round,
        });
        if session.messages.len() > MAX_COLLAB_MESSAGES {
            let excess = session.messages.len() - MAX_COLLAB_MESSAGES;
            session.messages.drain(0..excess);
        }
    }
}

pub(super) fn apply_collab_finished(state: &mut AgentState, ev: &CollabFinishedEvent) {
    if let Some(session) = state.collab_sessions.iter_mut().find(|c| c.id == ev.id) {
        session.status = CollabSessionStatus::Finished;
        session.outcome = Some(ev.outcome.clone());
        session.rounds = Some(ev.rounds);
    }
}

/// 更新 MCP / LSP server 状态镜像。
pub(super) fn upsert_mcp_started(state: &mut AgentState, ev: &McpServerStartedEvent) {
    state.mcp_servers.retain(|m| m.name != ev.server);
    state.mcp_servers.push(McpServerEntry {
        name: ev.server.clone(),
        status: ServerRuntimeStatus::Ready,
        tool_count: ev.tool_count,
        tool_names: ev.tool_names.clone(),
        transport: Some(ev.transport),
        error: None,
    });
}

pub(super) fn upsert_mcp_failed(state: &mut AgentState, ev: &McpServerFailedEvent) {
    state.mcp_servers.retain(|m| m.name != ev.server);
    state.mcp_servers.push(McpServerEntry {
        name: ev.server.clone(),
        status: ServerRuntimeStatus::Failed,
        tool_count: 0,
        tool_names: Vec::new(),
        transport: None,
        error: Some(ev.error.clone()),
    });
}

pub(super) fn upsert_lsp_started(state: &mut AgentState, ev: &LspServerStartedEvent) {
    state.lsp_servers.retain(|l| l.name != ev.server);
    state.lsp_servers.push(LspServerEntry {
        name: ev.server.clone(),
        status: ServerRuntimeStatus::Ready,
        methods: ev.methods.clone(),
        language_ids: ev.language_ids.clone(),
        error: None,
    });
}

pub(super) fn upsert_lsp_failed(state: &mut AgentState, ev: &LspServerFailedEvent) {
    state.lsp_servers.retain(|l| l.name != ev.server);
    state.lsp_servers.push(LspServerEntry {
        name: ev.server.clone(),
        status: ServerRuntimeStatus::Failed,
        methods: Vec::new(),
        language_ids: Vec::new(),
        error: Some(ev.error.clone()),
    });
}

/// 处理 Plan 域事件家族。
pub(super) fn apply_plan_request(state: &mut AgentState, ev: &PlanRequestEvent) {
    state.current.pending_plan = Some(PendingPlan {
        id: ev.plan_id.to_string(),
        kind: PendingPlanKind::Request,
        content: ev.task.clone(),
        path: None,
    });
}

pub(super) fn apply_plan_ready(state: &mut AgentState, ev: &PlanReadyEvent) {
    let plan_id = ev.plan_id.to_string();
    let path = ev.path.as_ref().map(|p| p.display().to_string());
    state.current.pending_plan = Some(PendingPlan {
        id: plan_id.clone(),
        kind: PendingPlanKind::Ready,
        content: ev.markdown.clone(),
        path: path.clone(),
    });
    state.current.plan = Some(PlanDocState {
        plan_id,
        markdown: ev.markdown.clone(),
        path,
        status: PlanDocStatus::Ready,
    });
    state.current.plan_draft = None;
    sync_plan_steps_from_markdown(&mut state.current.plan_steps, &ev.markdown);
}

pub(super) fn apply_plan_approved(state: &mut AgentState, ev: &PlanApprovedEvent) {
    let id = ev.plan_id.to_string();
    if let Some(plan) = state.current.plan.as_mut()
        && plan.plan_id == id
    {
        plan.status = PlanDocStatus::Approved;
    }
    if state
        .current
        .pending_plan
        .as_ref()
        .is_some_and(|p| p.id == id)
    {
        state.current.pending_plan = None;
    }
}

pub(super) fn apply_plan_rejected(state: &mut AgentState, ev: &PlanRejectedEvent) {
    let id = ev.plan_id.to_string();
    if let Some(plan) = state.current.plan.as_mut()
        && plan.plan_id == id
    {
        plan.status = PlanDocStatus::Rejected;
    }
    if state
        .current
        .pending_plan
        .as_ref()
        .is_some_and(|p| p.id == id)
    {
        state.current.pending_plan = None;
    }
}

pub(super) fn apply_plan_draft_updated(
    state: &mut AgentState,
    turn_id: &str,
    ev: &PlanDraftUpdatedEvent,
) {
    let path = ev.path.as_ref().map(|p| p.display().to_string());
    state.current.plan_draft = Some(PlanDraftState {
        draft_id: ev.draft_id.clone(),
        markdown: ev.markdown.clone(),
        path: path.clone(),
        updated_at: now_ms(),
    });
    sync_plan_steps_from_markdown(&mut state.current.plan_steps, &ev.markdown);
    if !turn_id.is_empty() {
        let idx = ensure_turn_idx(&mut state.current.turns, turn_id);
        for item in state.current.turns[idx].items.iter_mut().rev() {
            if let TurnItem::PlanDraft {
                draft_id,
                markdown,
                path: p,
            } = item
                && draft_id == &ev.draft_id
            {
                *markdown = ev.markdown.clone();
                *p = path;
                return;
            }
        }
        state.current.turns[idx].items.push(TurnItem::PlanDraft {
            draft_id: ev.draft_id.clone(),
            markdown: ev.markdown.clone(),
            path,
        });
    }
}

pub(super) fn apply_plan_step(state: &mut AgentState, ev: &PlanStepEvent) {
    let plan_id = ev.plan_id.to_string();
    if let Some(existing) = state
        .current
        .plan_steps
        .iter_mut()
        .find(|s| s.plan_id == plan_id && s.index == ev.index)
    {
        existing.status = ev.status;
        if let Some(title) = &ev.title {
            existing.title = title.clone();
        }
        return;
    }
    state.current.plan_steps.push(PlanStepState {
        plan_id,
        index: ev.index,
        title: ev.title.clone().unwrap_or_default(),
        status: ev.status,
    });
    state.current.plan_steps.sort_by_key(|s| s.index);
}
