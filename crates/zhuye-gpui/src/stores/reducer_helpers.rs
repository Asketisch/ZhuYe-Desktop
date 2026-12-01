//! Reducer 领域分组纯函数（保持主 `reducer.rs` 精炼可读）。

use zhuye_protocol::ToolOutput;
use zhuye_protocol::event_msg::{
    CollabFinishedEvent, CollabMessageEvent, CollabStartedEvent, ContextCompactedEvent,
    ContextCompactedStrategy, InteractionResolvedEvent, LspServerFailedEvent,
    LspServerStartedEvent, McpServerFailedEvent, McpServerStartedEvent, PlanApprovedEvent,
    PlanDraftUpdatedEvent, PlanReadyEvent, PlanRejectedEvent, PlanRequestEvent, PlanStepEvent,
    PromptSwitchedEvent, SubagentProgressEvent, SubagentProgressKind, TokenCountEvent,
};

use crate::stores::turns::{append_item, ensure_turn_idx};
use crate::stores::types::{
    AgentState, CollabMessageEntry, CollabSession, CollabSessionStatus, CompactionRecord,
    LspServerEntry, McpServerEntry, PendingPlan, PendingPlanKind, PlanDocState, PlanDocStatus,
    PlanDraftState, PlanStepState, PromptState, ServerRuntimeStatus, TodoItemState, TodoItemStatus,
    TokenSnapshot, TokenState, TurnItem, now_ms,
};

/// 更新 token 统计，并区分回合累计（`turn_total = true`）与单次模型调用。
pub fn apply_token_count(
    state: &mut AgentState,
    ev: &TokenCountEvent,
    auto_compact_candidate: &mut Option<(u32, Option<String>, Option<u32>)>,
) {
    let snap = TokenSnapshot {
        input: ev.input_tokens,
        output: ev.output_tokens,
        cached: ev.cached_tokens,
        cache_write: ev.cache_write_tokens,
        total: ev.total_tokens,
        cost_usd: ev.cost_usd,
    };

    if ev.turn_total {
        if let Some(existing) = state.tokens.as_mut() {
            existing.turn = snap;
        } else {
            state.tokens = Some(TokenState {
                turn: snap,
                ..TokenState::default()
            });
        }
        return;
    }

    let tokens = state.tokens.get_or_insert_with(TokenState::default);
    tokens.turn = snap;
    tokens.session_total = tokens
        .session_total
        .saturating_add(u64::from(ev.total_tokens));
    if let Some(cost) = ev.cost_usd {
        tokens.session_cost += cost;
    }
    tokens.last_call_input = ev.input_tokens;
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
        .or_else(|| state.session.as_ref().map(|s| s.model.clone()))
        .unwrap_or_else(|| "unknown".to_string());
    let bucket = tokens.by_model.entry(model_key).or_default();
    bucket.input = bucket.input.saturating_add(u64::from(ev.input_tokens));
    bucket.output = bucket.output.saturating_add(u64::from(ev.output_tokens));
    bucket.cached = bucket.cached.saturating_add(u64::from(ev.cached_tokens));
    bucket.cache_write = bucket
        .cache_write
        .saturating_add(u64::from(ev.cache_write_tokens));
    bucket.total = bucket.total.saturating_add(u64::from(ev.total_tokens));
    bucket.cost_usd += ev.cost_usd.unwrap_or(0.0);
    bucket.calls = bucket.calls.saturating_add(1);

    *auto_compact_candidate = Some((
        ev.input_tokens,
        ev.model.clone().or_else(|| tokens.last_model.clone()),
        state.context_window_size,
    ));
}

/// 清理当前回合结束/中止后的挂起交互。
pub fn clear_turn_pending_interactions(state: &mut AgentState) {
    state.pending_approvals.clear();
    state.pending_questions.clear();
    state.pending_ask_user.clear();
    state.pending_elicitations.clear();
    state.pending_plan = None;
}

/// 按 `request_id` 清理单一挂起交互。
pub fn apply_interaction_resolved(state: &mut AgentState, ev: &InteractionResolvedEvent) {
    let id = &ev.request_id;
    state.pending_approvals.retain(|a| &a.id != id);
    state.pending_questions.retain(|q| &q.id != id);
    state.pending_ask_user.retain(|u| &u.id != id);
    state.pending_elicitations.retain(|e| &e.id != id);
    if state.pending_plan.as_ref().is_some_and(|p| &p.id == id) {
        state.pending_plan = None;
    }
}

/// 处理子代理中间进度（同时更新侧栏 feed 与主对话时间线）。
pub fn apply_subagent_progress(state: &mut AgentState, turn_id: &str, ev: &SubagentProgressEvent) {
    state
        .subagents
        .feed
        .push(crate::stores::types::SubagentFeedEntry {
            child_id: ev.child_id.clone(),
            role: ev.role.clone(),
            text: ev.text.clone(),
            at: now_ms(),
        });
    if state.subagents.feed.len() > 200 {
        let excess = state.subagents.feed.len() - 200;
        state.subagents.feed.drain(0..excess);
    }

    match ev.kind {
        SubagentProgressKind::Message => {
            append_item(
                &mut state.turns,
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
                &mut state.turns,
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
            if let Some(turn) = state.turns.iter_mut().find(|t| t.id == turn_id) {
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
                &mut state.turns,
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
pub fn apply_context_compacted(state: &mut AgentState, turn_id: &str, ev: &ContextCompactedEvent) {
    if ev.strategy == ContextCompactedStrategy::Noop {
        return;
    }
    let saved = u64::from(ev.before_tokens.saturating_sub(ev.after_tokens));
    state.compactions.count += 1;
    state.compactions.removed_messages += ev.removed_messages;
    state.compactions.tokens_saved += saved;
    let label = format!("{:?}: {} msgs", ev.strategy, ev.removed_messages);
    state.compactions.last = Some(label);
    state.compactions.records.push(CompactionRecord {
        strategy: ev.strategy,
        removed_messages: ev.removed_messages,
        before_tokens: ev.before_tokens,
        after_tokens: ev.after_tokens,
        at: now_ms(),
    });
    if !turn_id.is_empty() {
        append_item(
            &mut state.turns,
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

/// 处理协作讨论生命周期三事件。
pub fn apply_collab_started(state: &mut AgentState, ev: &CollabStartedEvent) {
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
}

pub fn apply_collab_message(state: &mut AgentState, ev: &CollabMessageEvent) {
    if let Some(session) = state.collab_sessions.iter_mut().find(|c| c.id == ev.id) {
        session.messages.push(CollabMessageEntry {
            from: ev.from.clone(),
            kind: ev.kind.clone(),
            content: ev.content.clone(),
            round: ev.round,
        });
    }
}

pub fn apply_collab_finished(state: &mut AgentState, ev: &CollabFinishedEvent) {
    if let Some(session) = state.collab_sessions.iter_mut().find(|c| c.id == ev.id) {
        session.status = CollabSessionStatus::Finished;
        session.outcome = Some(ev.outcome.clone());
        session.rounds = Some(ev.rounds);
    }
}

/// 更新 MCP / LSP server 状态镜像。
pub fn upsert_mcp_started(state: &mut AgentState, ev: &McpServerStartedEvent) {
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

pub fn upsert_mcp_failed(state: &mut AgentState, ev: &McpServerFailedEvent) {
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

pub fn upsert_lsp_started(state: &mut AgentState, ev: &LspServerStartedEvent) {
    state.lsp_servers.retain(|l| l.name != ev.server);
    state.lsp_servers.push(LspServerEntry {
        name: ev.server.clone(),
        status: ServerRuntimeStatus::Ready,
        methods: ev.methods.clone(),
        language_ids: ev.language_ids.clone(),
        error: None,
    });
}

pub fn upsert_lsp_failed(state: &mut AgentState, ev: &LspServerFailedEvent) {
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
pub fn apply_plan_request(state: &mut AgentState, ev: &PlanRequestEvent) {
    state.pending_plan = Some(PendingPlan {
        id: ev.plan_id.to_string(),
        kind: PendingPlanKind::Request,
        content: ev.task.clone(),
        path: None,
    });
}

pub fn apply_plan_ready(state: &mut AgentState, ev: &PlanReadyEvent) {
    let plan_id = ev.plan_id.to_string();
    let path = ev.path.as_ref().map(|p| p.display().to_string());
    state.pending_plan = Some(PendingPlan {
        id: plan_id.clone(),
        kind: PendingPlanKind::Ready,
        content: ev.markdown.clone(),
        path: path.clone(),
    });
    state.plan = Some(PlanDocState {
        plan_id,
        markdown: ev.markdown.clone(),
        path,
        status: PlanDocStatus::Ready,
    });
    state.plan_draft = None;
}

pub fn apply_plan_approved(state: &mut AgentState, ev: &PlanApprovedEvent) {
    let id = ev.plan_id.to_string();
    if let Some(plan) = state.plan.as_mut()
        && plan.plan_id == id
    {
        plan.status = PlanDocStatus::Approved;
    }
    if state.pending_plan.as_ref().is_some_and(|p| p.id == id) {
        state.pending_plan = None;
    }
}

pub fn apply_plan_rejected(state: &mut AgentState, ev: &PlanRejectedEvent) {
    let id = ev.plan_id.to_string();
    if let Some(plan) = state.plan.as_mut()
        && plan.plan_id == id
    {
        plan.status = PlanDocStatus::Rejected;
    }
    if state.pending_plan.as_ref().is_some_and(|p| p.id == id) {
        state.pending_plan = None;
    }
}

pub fn apply_plan_draft_updated(state: &mut AgentState, turn_id: &str, ev: &PlanDraftUpdatedEvent) {
    let path = ev.path.as_ref().map(|p| p.display().to_string());
    state.plan_draft = Some(PlanDraftState {
        draft_id: ev.draft_id.clone(),
        markdown: ev.markdown.clone(),
        path: path.clone(),
        updated_at: now_ms(),
    });
    if !turn_id.is_empty() {
        let idx = ensure_turn_idx(&mut state.turns, turn_id);
        for item in state.turns[idx].items.iter_mut().rev() {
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
        state.turns[idx].items.push(TurnItem::PlanDraft {
            draft_id: ev.draft_id.clone(),
            markdown: ev.markdown.clone(),
            path,
        });
    }
}

pub fn apply_plan_step(state: &mut AgentState, ev: &PlanStepEvent) {
    let plan_id = ev.plan_id.to_string();
    if let Some(existing) = state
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
    state.plan_steps.push(PlanStepState {
        plan_id,
        index: ev.index,
        title: ev.title.clone().unwrap_or_default(),
        status: ev.status,
    });
    state.plan_steps.sort_by_key(|s| s.index);
}

/// 比较 `prompt_switched` 前后实际生效结果是否真的变化（避免切会话误弹 toast）。
pub fn should_toast_prompt_switched(prev: Option<&PromptState>, ev: &PromptSwitchedEvent) -> bool {
    let Some(prev) = prev else {
        return true;
    };
    if prev.active_layers != ev.active_layers {
        return true;
    }
    if prev.selection != ev.selection {
        return true;
    }
    if prev.profile != ev.profile {
        return true;
    }
    false
}

/// 从 `TodoWrite` 工具输出 `metadata.todos` 解析完整待办数组。
pub fn parse_todos_from_metadata(meta: &serde_json::Value) -> Option<Vec<TodoItemState>> {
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

/// 在 `TodoWrite` 成功收尾时覆盖同步 `state.todos`。
pub fn apply_todos_from_tool_end(
    state: &mut AgentState,
    tool_name: Option<&str>,
    is_error: bool,
    output: &ToolOutput,
) {
    if is_error || tool_name != Some("TodoWrite") {
        return;
    }
    if let Some(todos) = parse_todos_from_metadata(&output.metadata) {
        state.todos = todos;
    }
}
