//! 协议事件全覆盖状态归约器（穷举匹配 `zhuye_protocol::EventMsg` 全部 62 个变体）。

use zhuye_protocol::event_msg::{
    AbortReason, EventMsg, QuotaExhaustedEvent, RoutingEvent, TurnStatus,
};
use zhuye_protocol::{EVENT_ID_NONE, Event};

use crate::stores::reducer_gates::{
    apply_approval_request, apply_ask_user_input, apply_ask_user_question, apply_error_event,
    apply_mcp_elicitation, apply_prompt_list, apply_prompt_switched, apply_routing_event,
    apply_stream_error, clear_finished_question_gate, sandbox_network_block_toast,
};
use crate::stores::reducer_helpers::{
    apply_collab_finished, apply_collab_message, apply_collab_started, apply_context_compacted,
    apply_interaction_resolved, apply_plan_approved, apply_plan_draft_updated, apply_plan_ready,
    apply_plan_rejected, apply_plan_request, apply_plan_step, apply_subagent_progress,
    apply_todos_from_tool_begin, apply_todos_from_tool_end, apply_token_count,
    clear_turn_pending_interactions, upsert_lsp_failed, upsert_lsp_started, upsert_mcp_failed,
    upsert_mcp_started,
};
use crate::stores::turns::{
    abort_turn_or_latest_streaming, append_assistant_delta, append_item, append_thinking_delta,
    append_tool_args_delta, append_tool_output_delta, complete_tool, finalize_assistant_text,
    mark_turn, reset_assistant_streaming_item, rewind_turns, summarize_args, summarize_tool_output,
};
use crate::stores::types::{
    AgentState, ContextCompositionState, LoadedPluginInfo, McpInvocationEntry, SessionConfigMirror,
    Toast, ToastKind, ToolCallStatus, TurnItem, TurnRunStatus, now_ms,
};

/// Reducer 在归约完一条事件后向外围控制器发出的纯粹副作用描述。
#[derive(Debug, Clone, Default)]
pub struct ReduceEffects {
    /// 需要产生或显示的轻提示条目（包含国际化键或格式化原文）。
    pub toasts: Vec<PendingToast>,
    /// 本次事件让回合并发完成或中断，需要检查排队消息排空。
    pub drain_queue: bool,
    /// 收到单次 `token_count`，触发自动压缩阈值检查。
    pub auto_compact_check: Option<(u32, Option<String>, Option<u32>)>,
    /// 触发了代码修改 Unified Diff，供 `EditorStore` 登记审查 hunk。
    pub recorded_diff: Option<(String, String)>,
    /// 收到 `routing(GroupDrained | SpecFallback)`，通知持久化跟随。
    pub routing_failover: Option<RoutingEvent>,
    /// 收到 `quota_exhausted`，供兜底切换控制器检查。
    pub quota_exhausted: Option<QuotaExhaustedEvent>,
    /// 收到 Error 时附带错误体，供文本特征兜底判定。
    pub error_failover_check: Option<(String, String, Option<serde_json::Value>)>,
    /// `PROMPT_PROFILE_NOT_FOUND`：需要清理陈旧提示词选择缓存并重新查询 `prompt_list`。
    pub clear_stale_prompt_selection: bool,
    /// `submission_closed` / `shutdown_complete` / 扩展重扫 / side-channel 更新信号。
    pub submission_closed: Option<String>,
    pub shutdown_complete: bool,
    pub extensions_rescanned: bool,
    pub side_channel_changed: bool,
    pub subagent_status_updated: bool,
}

/// 延迟生成国际化文案的 Toast 指令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingToast {
    pub kind: ToastKind,
    pub i18n_key: Option<&'static str>,
    pub raw_message: Option<String>,
    pub vars: Vec<(&'static str, String)>,
}

impl PendingToast {
    pub fn raw(kind: ToastKind, msg: impl Into<String>) -> Self {
        Self {
            kind,
            i18n_key: None,
            raw_message: Some(msg.into()),
            vars: Vec::new(),
        }
    }

    pub fn key(kind: ToastKind, key: &'static str, vars: Vec<(&'static str, String)>) -> Self {
        Self {
            kind,
            i18n_key: Some(key),
            raw_message: None,
            vars,
        }
    }
}

/// 对 `AgentState` 原地归约单条协议事件（全 62 变体穷举，编译器强制奇偶同步）。
pub fn reduce_event(state: &mut AgentState, event: &Event) -> ReduceEffects {
    let mut effects = ReduceEffects::default();
    let event_id = event.id.as_str();

    match &event.msg {
        // ── 生命周期 ───────────────────────────────────────────────
        EventMsg::SessionConfigured(ev) => {
            state.session = Some(SessionConfigMirror {
                session_id: ev.session_id.to_string(),
                model: ev.model.clone(),
                provider: ev.provider.clone(),
                effort: state.session.as_ref().and_then(|s| s.effort),
            });
            if ev.context_window_size.is_some() {
                state.context_window_size = ev.context_window_size;
            }
        }
        EventMsg::TurnStarted(ev) => {
            let rollout = ev.turn_id.to_string();
            if let Some(t) = state.turns.iter_mut().find(|t| t.id == event_id) {
                t.rollout_id = Some(rollout);
                t.status = TurnRunStatus::Streaming;
            } else if !event_id.is_empty() && event_id != EVENT_ID_NONE {
                state.turns.push(crate::stores::types::Turn {
                    id: event_id.to_string(),
                    rollout_id: Some(rollout),
                    items: Vec::new(),
                    status: TurnRunStatus::Streaming,
                    tokens: None,
                    duration_ms: None,
                    completed_at: None,
                    complete_status: None,
                });
            }
        }
        EventMsg::TurnComplete(ev) => {
            let target_id = resolve_turn_key(state, event_id, Some(&ev.turn_id.to_string()));
            let snap = crate::stores::types::TokenSnapshot {
                input: ev.usage.input_tokens,
                output: ev.usage.output_tokens,
                cached: ev.usage.cached_tokens,
                cache_write: ev.usage.cache_write_tokens,
                total: ev.usage.total_tokens,
                cost_usd: None,
            };
            mark_turn(
                &mut state.turns,
                &target_id,
                TurnRunStatus::Done,
                Some(snap),
                Some(ev.status),
            );
            if ev.status != TurnStatus::Success {
                let note = match ev.status {
                    TurnStatus::MaxIterations => "turn reached maximum iterations",
                    TurnStatus::TokenBudgetExceeded => {
                        "turn stopped: session token budget exceeded"
                    }
                    TurnStatus::Stopped => "turn stopped early",
                    TurnStatus::Success => "",
                };
                if !note.is_empty() {
                    append_item(
                        &mut state.turns,
                        &target_id,
                        TurnItem::SystemNote {
                            text: note.to_string(),
                        },
                    );
                }
            }
            clear_turn_pending_interactions(state);
            effects.drain_queue = true;
        }
        EventMsg::TurnAborted(ev) => {
            let rollout_s = ev.turn_id.to_string();
            let target_id = resolve_turn_key(state, event_id, Some(&rollout_s));
            abort_turn_or_latest_streaming(&mut state.turns, &target_id);
            if let AbortReason::Error { code, message } = &ev.reason {
                state.last_error = Some(message.clone());
                let active_id = state
                    .turns
                    .iter()
                    .rev()
                    .find(|t| t.id == target_id || t.rollout_id.as_deref() == Some(&rollout_s))
                    .map(|t| t.id.clone())
                    .unwrap_or_else(|| target_id.clone());
                if !active_id.is_empty() {
                    append_item(
                        &mut state.turns,
                        &active_id,
                        TurnItem::Error {
                            code: code.clone(),
                            message: message.clone(),
                        },
                    );
                }
            }
            clear_turn_pending_interactions(state);
            effects.drain_queue = true;
        }
        EventMsg::TurnRewound(ev) => {
            rewind_turns(&mut state.turns, ev.to_turn_id.as_deref());
            state.plan_draft = None;
            clear_turn_pending_interactions(state);
            if ev.truncated_after > 0 {
                effects.toasts.push(PendingToast::key(
                    ToastKind::Info,
                    "toast.rewound",
                    vec![("count", ev.truncated_after.to_string())],
                ));
            }
        }
        EventMsg::SubmissionClosed => {
            if !event_id.is_empty() {
                effects.submission_closed = Some(event_id.to_string());
            }
        }
        EventMsg::ShutdownComplete => {
            clear_turn_pending_interactions(state);
            effects.shutdown_complete = true;
        }

        // ── LLM 输出与用量 ─────────────────────────────────────────
        EventMsg::AgentMessage(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            finalize_assistant_text(&mut state.turns, &tid, &ev.text);
        }
        EventMsg::AgentMessageDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_assistant_delta(&mut state.turns, &tid, &ev.delta);
        }
        EventMsg::AgentMessageReset(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            reset_assistant_streaming_item(&mut state.turns, &tid);
            effects.toasts.push(PendingToast::raw(
                ToastKind::Warn,
                format!("{} (retry in {}ms)", ev.reason_code, ev.retry_in_ms),
            ));
        }
        EventMsg::ThinkingDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_thinking_delta(&mut state.turns, &tid, &ev.delta, ev.kind);
        }
        EventMsg::TokenCount(ev) => {
            apply_token_count(state, ev, &mut effects.auto_compact_check);
        }
        EventMsg::ContextComposition(ev) => {
            state.context_composition = Some(ContextCompositionState {
                categories: ev.categories.clone(),
                updated_at: now_ms(),
            });
        }

        // ── 工具调用流 ─────────────────────────────────────────────
        EventMsg::ToolCallBegin(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            let args_summary = summarize_args(&ev.args, Some(&ev.tool_name));
            apply_todos_from_tool_begin(state, &ev.tool_name, &ev.args);
            append_item(
                &mut state.turns,
                &tid,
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
        EventMsg::ToolCallArgsDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_tool_args_delta(&mut state.turns, &tid, &ev.call_id, &ev.delta);
        }
        EventMsg::ToolCallOutputDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_tool_output_delta(&mut state.turns, &tid, &ev.call_id, &ev.delta);
        }
        EventMsg::ToolCallEnd(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            let summary = summarize_tool_output(&ev.output);
            if let (Some(path), Some(diff)) = (summary.path, summary.diff) {
                effects.recorded_diff = Some((path, diff));
            }
            let matched_tool = complete_tool(
                &mut state.turns,
                &tid,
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
        EventMsg::ToolExecutionRequest(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_item(
                &mut state.turns,
                &tid,
                TurnItem::SystemNote {
                    text: format!(
                        "remote tool execution request: {} ({})",
                        ev.tool, ev.call_id
                    ),
                },
            );
        }

        // ── 子代理 & side-channel ───────────────────────────────────
        EventMsg::SubagentProgress(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            apply_subagent_progress(state, &tid, ev);
        }
        EventMsg::SideChannelStarted(_)
        | EventMsg::SideChannelFinished(_)
        | EventMsg::SideChannelStatus(_) => {
            effects.side_channel_changed = true;
        }
        EventMsg::SubagentStatus(ev) => {
            state.subagents.last_status = Some(ev.children.clone());
            effects.subagent_status_updated = true;
        }

        // ── 人机交互挂起门 ─────────────────────────────────────────
        EventMsg::ApprovalRequest(ev) => apply_approval_request(state, ev),
        EventMsg::InteractionResolved(ev) => apply_interaction_resolved(state, ev),
        EventMsg::AskUserQuestion(ev) => apply_ask_user_question(state, ev),
        EventMsg::AskUserInput(ev) => apply_ask_user_input(state, ev),
        EventMsg::PermissionBubble(ev) => {
            let msg = match &ev.args_preview {
                Some(args) => format!("{} ({args})", ev.tool_name),
                None => ev.tool_name.clone(),
            };
            effects.toasts.push(PendingToast::raw(ToastKind::Info, msg));
        }

        // ── 压缩 / 错误 / 配置 / 路由 ─────────────────────────────
        EventMsg::ContextCompacted(ev) => {
            let tid = resolve_existing_or_empty_turn(state, event_id);
            apply_context_compacted(state, &tid, ev);
        }
        EventMsg::Error(ev) => apply_error_event(state, event_id, ev, &mut effects),
        EventMsg::StreamError(ev) => apply_stream_error(state, ev, &mut effects),
        EventMsg::ConfigReloaded(_) => {
            state.config_reloaded_at = Some(now_ms());
            effects.toasts.push(PendingToast::key(
                ToastKind::Info,
                "toast.configReloaded",
                vec![],
            ));
        }
        EventMsg::Routing(ev) => apply_routing_event(state, ev, &mut effects),

        // ── Collab / MCP / LSP ──────────────────────────────────────
        EventMsg::CollabStarted(ev) => apply_collab_started(state, ev),
        EventMsg::CollabMessage(ev) => apply_collab_message(state, ev),
        EventMsg::CollabFinished(ev) => apply_collab_finished(state, ev),
        EventMsg::McpServerStarted(ev) => upsert_mcp_started(state, ev),
        EventMsg::McpServerFailed(ev) => upsert_mcp_failed(state, ev),
        EventMsg::McpToolInvoked(ev) => {
            state.mcp_invocations.push(McpInvocationEntry {
                server: ev.server.clone(),
                tool: ev.tool.clone(),
                call_id: ev.call_id.clone(),
                at: now_ms(),
            });
            if state.mcp_invocations.len() > 100 {
                let excess = state.mcp_invocations.len() - 100;
                state.mcp_invocations.drain(0..excess);
            }
        }
        EventMsg::McpElicitation(ev) => apply_mcp_elicitation(state, ev),
        EventMsg::LspServerStarted(ev) => upsert_lsp_started(state, ev),
        EventMsg::LspServerFailed(ev) => upsert_lsp_failed(state, ev),

        // ── Plan & 权限模式 ────────────────────────────────────────
        EventMsg::PlanRequest(ev) => apply_plan_request(state, ev),
        EventMsg::PlanReady(ev) => apply_plan_ready(state, ev),
        EventMsg::PlanApproved(ev) => apply_plan_approved(state, ev),
        EventMsg::PlanRejected(ev) => apply_plan_rejected(state, ev),
        EventMsg::PermissionModeChanged(ev) => {
            state.permission_mode = ev.to.as_str().to_string();
        }
        EventMsg::PlanDraftUpdated(ev) => {
            let tid = resolve_existing_or_empty_turn(state, event_id);
            apply_plan_draft_updated(state, &tid, ev);
        }
        EventMsg::PlanStep(ev) => apply_plan_step(state, ev),

        // ── 插件 / 配额 / 提示词 / 安全统计 / 恢复 / 预算 ──────────
        EventMsg::PluginLoaded(ev) => {
            state.loaded_plugins.retain(|p| p.plugin != ev.plugin);
            state.loaded_plugins.push(LoadedPluginInfo {
                plugin: ev.plugin.clone(),
                scope: ev.scope.clone(),
                version: ev.version.clone(),
                skill_count: ev.skill_count,
                command_count: ev.command_count,
            });
        }
        EventMsg::QuotaExhausted(ev) => {
            effects.quota_exhausted = Some(ev.clone());
            effects.toasts.push(PendingToast::raw(
                ToastKind::Warn,
                format!("Quota exhausted: {}/{}", ev.provider, ev.label),
            ));
        }
        EventMsg::PromptList(ev) => apply_prompt_list(state, ev),
        EventMsg::PromptSwitched(ev) => apply_prompt_switched(state, ev, &mut effects),
        EventMsg::ExtensionsRescanned(ev) => {
            effects.extensions_rescanned = true;
            effects.toasts.push(PendingToast::raw(
                ToastKind::Info,
                format!("extensions rescanned: {} skills", ev.skills),
            ));
        }
        EventMsg::GuardStats(ev) => {
            state.guard_stats = Some(ev.clone());
        }
        EventMsg::CacheWarming(_)
        | EventMsg::StreamRecoveryStarted(_)
        | EventMsg::StreamRecoveryAnchorSelected(_)
        | EventMsg::StreamRecoveryTailDiscarded(_)
        | EventMsg::StreamRecoveryRetryStarted(_) => {}
        EventMsg::ToolExecutionUncertain(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_item(
                &mut state.turns,
                &tid,
                TurnItem::SystemNote {
                    text: format!(
                        "tool execution uncertain after recovery: {} ({})",
                        ev.tool_name, ev.call_id
                    ),
                },
            );
        }
        EventMsg::TaskBudgetSnapshot(_) => {}
    }

    effects
}

fn resolve_turn_key(state: &AgentState, event_id: &str, rollout_id: Option<&str>) -> String {
    if !event_id.is_empty() && state.turns.iter().any(|t| t.id == event_id) {
        return event_id.to_string();
    }
    if let Some(rid) = rollout_id
        && let Some(found) = state
            .turns
            .iter()
            .rev()
            .find(|t| t.rollout_id.as_deref() == Some(rid) || t.id == rid)
    {
        return found.id.clone();
    }
    event_id.to_string()
}

fn resolve_active_turn_id(state: &AgentState, event_id: &str) -> String {
    if !event_id.is_empty() && event_id != EVENT_ID_NONE {
        return event_id.to_string();
    }
    state
        .turns
        .last()
        .map(|t| t.id.clone())
        .unwrap_or_else(|| "__system__".to_string())
}

fn resolve_existing_or_empty_turn(state: &AgentState, event_id: &str) -> String {
    if !event_id.is_empty() && event_id != EVENT_ID_NONE {
        return event_id.to_string();
    }
    state
        .turns
        .iter()
        .rev()
        .find(|t| t.status == TurnRunStatus::Streaming)
        .map(|t| t.id.clone())
        .unwrap_or_default()
}

/// 将收集到的 Toast 追加进状态（仅保留最近 5 条，避免瞬时堆叠溢出）。
pub fn push_toast(state: &mut AgentState, kind: ToastKind, message: String) {
    state.toasts.push(Toast {
        id: uuid::Uuid::new_v4().to_string(),
        kind,
        message,
        created_at: now_ms(),
    });
    if state.toasts.len() > 5 {
        let excess = state.toasts.len() - 5;
        state.toasts.drain(0..excess);
    }
}
