//! 协议事件全覆盖状态归约器（穷举匹配 `zhuye_protocol::EventMsg` 全部 76 个变体）。

use zhuye_protocol::event_msg::{
    AbortReason, EventMsg, QuotaExhaustedEvent, RoutingEvent, TurnStatus,
};
use zhuye_protocol::{EVENT_ID_NONE, Event};

mod background;
mod diagnostics;
mod gates;
mod helpers;
mod prompts;
mod todos;

pub use self::diagnostics::push_toast;
use self::diagnostics::{resolve_active_turn_id, resolve_existing_or_empty_turn, resolve_turn_key};
pub(in crate::stores) use self::helpers::clear_turn_pending_interactions;
pub(in crate::stores) use self::todos::{parse_todos_from_metadata, sync_plan_steps_from_markdown};

use self::gates::{
    apply_approval_request, apply_ask_user_input, apply_ask_user_question, apply_error_event,
    apply_mcp_elicitation, apply_routing_event, apply_stream_error, apply_tool_call_begin,
    apply_tool_call_end,
};
use self::helpers::{
    apply_collab_finished, apply_collab_message, apply_collab_started, apply_context_compacted,
    apply_interaction_resolved, apply_plan_approved, apply_plan_draft_updated, apply_plan_ready,
    apply_plan_rejected, apply_plan_request, apply_plan_step, apply_subagent_progress,
    apply_token_count, upsert_lsp_failed, upsert_lsp_started, upsert_mcp_failed,
    upsert_mcp_started,
};
use self::prompts::{apply_prompt_list, apply_prompt_switched};
use crate::stores::turns::{
    abort_turn_or_latest_streaming, append_assistant_delta, append_item, append_thinking_delta,
    append_tool_args_delta, append_tool_output_delta, finalize_assistant_text, mark_turn,
    reset_assistant_streaming_item, rewind_turns,
};
use crate::stores::types::{
    AgentState, ContextCompositionState, LoadedPluginInfo, McpInvocationEntry, SessionConfigMirror,
    ToastKind, TurnItem, TurnRunStatus, now_ms,
};

/// Reducer 在归约完一条事件后向外围控制器发出的纯粹副作用描述。
#[derive(Debug, Clone, Default)]
pub struct ReduceEffects {
    /// 需要产生或显示的轻提示条目（包含国际化键或格式化原文）。
    pub toasts: Vec<PendingToast>,
    /// 需要按当前语言物化进回合时间线的系统提示项。
    pub system_notes: Vec<PendingSystemNote>,
    /// 本次事件让回合并发完成或中断，需要检查排队消息排空。
    pub drain_queue: bool,
    /// 收到单次 `token_count`，触发自动压缩阈值检查。
    pub auto_compact_check: Option<(u32, Option<String>, Option<u32>)>,
    /// 触发了代码修改 Unified Diff，供 `EditorStore` 登记审查 hunk。
    pub recorded_diff: Option<(String, String)>,
    /// 收到 `routing(GroupDrained | SpecFallback)`，通知持久化跟随。
    pub routing_failover: Option<RoutingEvent>,
    /// 收到 `quota_exhausted`，供严格 Failover 控制器结合 `model_registry` 校验整组耗尽。
    pub quota_exhausted: Option<QuotaExhaustedEvent>,
    /// 收到 Error 时附带错误体，供 Failover 控制器做错误判决（区分硬耗尽 / 上游不可用 / 临时冷却）。
    pub error_failover_check: Option<(String, String, Option<serde_json::Value>)>,
    /// `PROMPT_PROFILE_NOT_FOUND`：需要清理陈旧提示词选择缓存并重新查询 `prompt_list`。
    pub clear_stale_prompt_selection: bool,
    /// `submission_closed` / `shutdown_complete` / 扩展重扫 / side-channel 更新信号。
    pub submission_closed: Option<String>,
    pub shutdown_complete: bool,
    pub extensions_rescanned: bool,
    pub side_channel_changed: bool,
    pub subagent_status_updated: bool,
    /// 会话标题更新或分叉完成时触发侧栏会话列表刷新。
    pub refresh_sessions: bool,
}

/// 需要按活跃语言物化为 `TurnItem::SystemNote` 的延时系统提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSystemNote {
    pub turn_id: String,
    pub i18n_key: &'static str,
    pub vars: Vec<(&'static str, String)>,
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

/// 对 `AgentState` 原地归约单条协议事件（全 76 变体穷举，编译器强制奇偶同步）。
pub fn reduce_event(state: &mut AgentState, event: &Event) -> ReduceEffects {
    let mut effects = ReduceEffects::default();
    let event_id = event.id.as_str();

    match &event.msg {
        // ── 生命周期 ───────────────────────────────────────────────
        EventMsg::SessionConfigured(ev) => {
            state.current.session = Some(SessionConfigMirror {
                session_id: ev.session_id.to_string(),
                model: ev.model.clone(),
                provider: ev.provider.clone(),
                effort: state.current.session.as_ref().and_then(|s| s.effort),
            });
            if ev.context_window_size.is_some() {
                state.current.context_window_size = ev.context_window_size;
            }
            state.current.remote_status_rev = state.current.remote_status_rev.wrapping_add(1);
        }
        EventMsg::TurnStarted(ev) => {
            state.current.awaiting_continuation = false;
            let rollout = ev.turn_id.to_string();
            if let Some(t) = state.current.turns.iter_mut().find(|t| t.id == event_id) {
                t.rollout_id = Some(rollout);
                t.status = TurnRunStatus::Streaming;
            } else if !event_id.is_empty() && event_id != EVENT_ID_NONE {
                state.current.turns.push(crate::stores::types::Turn {
                    id: event_id.to_string(),
                    rollout_id: Some(rollout),
                    items: Vec::new(),
                    status: TurnRunStatus::Streaming,
                    tokens: None,
                    duration_ms: None,
                    completed_at: None,
                    complete_status: None,
                });
                self::background::maybe_append_background_wake_note(state, event_id);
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
                &mut state.current.turns,
                &target_id,
                TurnRunStatus::Done,
                Some(snap),
                Some(ev.status),
            );
            if ev.status != TurnStatus::Success {
                let note_key = match ev.status {
                    TurnStatus::MaxIterations => Some("chat.turn.maxIterationsHint"),
                    TurnStatus::TokenBudgetExceeded => Some("chat.turn.tokenBudgetHint"),
                    TurnStatus::Stopped => Some("chat.turn.stoppedHint"),
                    TurnStatus::Success => None,
                };
                if let Some(key) = note_key {
                    effects.system_notes.push(PendingSystemNote {
                        turn_id: target_id.clone(),
                        i18n_key: key,
                        vars: Vec::new(),
                    });
                    if matches!(
                        ev.status,
                        TurnStatus::MaxIterations | TurnStatus::TokenBudgetExceeded
                    ) {
                        effects
                            .toasts
                            .push(PendingToast::key(ToastKind::Warn, key, Vec::new()));
                    }
                }
            }
            clear_turn_pending_interactions(state);
            state.current.awaiting_continuation = ev.has_pending_continuation;
            effects.drain_queue = ev.status == TurnStatus::Success && !ev.has_pending_continuation;
        }
        EventMsg::TurnAborted(ev) => {
            let rollout_s = ev.turn_id.to_string();
            let target_id = resolve_turn_key(state, event_id, Some(&rollout_s));
            abort_turn_or_latest_streaming(&mut state.current.turns, &target_id);
            if let AbortReason::Error { code, message } = &ev.reason {
                state.current.last_error = Some(message.clone());
                let active_id = state
                    .current
                    .turns
                    .iter()
                    .rev()
                    .find(|t| t.id == target_id || t.rollout_id.as_deref() == Some(&rollout_s))
                    .map(|t| t.id.clone())
                    .unwrap_or_else(|| target_id.clone());
                if !active_id.is_empty() {
                    append_item(
                        &mut state.current.turns,
                        &active_id,
                        TurnItem::Error {
                            code: code.clone(),
                            message: message.clone(),
                        },
                    );
                }
            }
            clear_turn_pending_interactions(state);
            state.current.awaiting_continuation = false;
        }
        EventMsg::TurnRewound(ev) => {
            if rewind_turns(&mut state.current.turns, ev.to_turn_id.as_deref()) {
                state.current.plan_draft = None;
                clear_turn_pending_interactions(state);
            }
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
            finalize_assistant_text(&mut state.current.turns, &tid, &ev.text);
        }
        EventMsg::AgentMessageDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_assistant_delta(&mut state.current.turns, &tid, &ev.delta);
        }
        EventMsg::AgentMessageReset(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            reset_assistant_streaming_item(&mut state.current.turns, &tid);
            effects.toasts.push(PendingToast::raw(
                ToastKind::Warn,
                format!("{} (retry in {}ms)", ev.reason_code, ev.retry_in_ms),
            ));
        }
        EventMsg::ThinkingDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_thinking_delta(&mut state.current.turns, &tid, &ev.delta, ev.kind);
        }
        EventMsg::TokenCount(ev) => {
            apply_token_count(state, ev, &mut effects.auto_compact_check);
        }
        EventMsg::ContextComposition(ev) => {
            state.current.context_composition = Some(ContextCompositionState {
                categories: ev.categories.clone(),
                updated_at: now_ms(),
            });
        }

        // ── 工具调用流 ─────────────────────────────────────────────
        EventMsg::ToolCallBegin(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            apply_tool_call_begin(state, &tid, ev);
        }
        EventMsg::ToolCallArgsDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_tool_args_delta(&mut state.current.turns, &tid, &ev.call_id, &ev.delta);
        }
        EventMsg::ToolCallOutputDelta(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_tool_output_delta(&mut state.current.turns, &tid, &ev.call_id, &ev.delta);
        }
        EventMsg::ToolCallEnd(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            apply_tool_call_end(state, &tid, ev, &mut effects);
        }
        EventMsg::ToolExecutionRequest(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            append_item(
                &mut state.current.turns,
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
            apply_subagent_progress(state, ev);
        }
        EventMsg::SideChannelStarted(_)
        | EventMsg::SideChannelFinished(_)
        | EventMsg::SideChannelStatus(_) => {
            effects.side_channel_changed = true;
        }
        EventMsg::SubagentStatus(ev) => {
            state.current.subagents.last_status = Some(ev.children.clone());
            effects.subagent_status_updated = true;
        }

        // ── 人机交互挂起门 ─────────────────────────────────────────
        EventMsg::ApprovalRequest(ev) => apply_approval_request(state, ev),
        EventMsg::InteractionResolved(ev) => apply_interaction_resolved(state, ev),
        EventMsg::AskUserQuestion(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            apply_ask_user_question(state, &tid, ev);
        }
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
            state.current.permission_mode = ev.to.as_str().to_string();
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
        EventMsg::CacheWarming(ev) => self::diagnostics::apply_cache_warming(state, ev),
        EventMsg::StreamRecoveryStarted(ev) => {
            self::diagnostics::apply_stream_recovery(state, ev, true, &mut effects)
        }
        EventMsg::StreamRecoveryAnchorSelected(ev)
        | EventMsg::StreamRecoveryTailDiscarded(ev)
        | EventMsg::StreamRecoveryRetryStarted(ev) => {
            self::diagnostics::apply_stream_recovery(state, ev, false, &mut effects)
        }
        EventMsg::ToolExecutionUncertain(ev) => {
            let tid = resolve_active_turn_id(state, event_id);
            self::diagnostics::apply_tool_execution_uncertain(
                &tid,
                &ev.tool_name,
                &ev.call_id,
                &mut effects,
            );
        }
        EventMsg::TaskBudgetSnapshot(ev) => self::diagnostics::apply_task_budget(state, ev),
        EventMsg::BackgroundTaskUpdated(ev) => {
            self::background::apply_background_task_updated(state, ev, &mut effects);
        }
        EventMsg::WorkspaceChanges(ev) => self::diagnostics::apply_workspace_changes(state, ev),
        EventMsg::PluginsConfigured(ev) | EventMsg::PluginState(ev) => {
            state.current.plugin_capabilities = Some(ev.clone());
        }
        EventMsg::ToolExecutionCancel(ev) => {
            self::diagnostics::apply_tool_execution_cancel(state, ev);
        }
        EventMsg::Custom(ev) if ev.kind == "zhuye.remote_user_input" => {
            if let Some(text) = ev
                .payload
                .get("text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let sub_id = ev
                    .payload
                    .get("submission_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(event_id);
                let is_steer = ev
                    .payload
                    .get("is_steer")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let label = if is_steer {
                    format!("[移动端引导] {text}")
                } else {
                    text.to_string()
                };
                let already_has = state
                    .current
                    .turns
                    .iter()
                    .find(|t| t.id == sub_id)
                    .is_some_and(|t| {
                        t.items
                            .iter()
                            .any(|it| matches!(it, TurnItem::UserText { .. }))
                    });
                if !already_has && !sub_id.is_empty() && sub_id != EVENT_ID_NONE {
                    append_item(
                        &mut state.current.turns,
                        sub_id,
                        TurnItem::UserText { text: label },
                    );
                }
            }
        }
        EventMsg::SteerDrained(ev) => diagnostics::apply_steer_drained(ev, &mut effects),
        EventMsg::PendingInteractions(ev) => {
            if state.current.loaded_session_id.as_deref()
                == Some(ev.session_id.to_string().as_str())
                || state.current.loaded_session_id.is_none()
            {
                let mut known_ids: Vec<String> = state
                    .current
                    .pending_approvals
                    .iter()
                    .map(|a| a.id.clone())
                    .collect();
                known_ids.extend(state.current.pending_questions.iter().map(|q| q.id.clone()));
                known_ids.extend(state.current.pending_ask_user.iter().map(|u| u.id.clone()));
                known_ids.extend(
                    state
                        .current
                        .pending_elicitations
                        .iter()
                        .map(|e| e.id.clone()),
                );
                if let Some(p) = state.current.pending_plan.as_ref() {
                    known_ids.push(p.id.clone());
                }
                for msg in crate::stores::pending_gates::gates_to_synthetic_events(
                    &ev.interactions,
                    &known_ids,
                ) {
                    let syn = Event::new(EVENT_ID_NONE, msg);
                    let _ = reduce_event(state, &syn);
                }
            }
        }
        EventMsg::SessionTitleUpdated(ev) => {
            tracing::debug!(
                session_id = %ev.session_id,
                title = %ev.title,
                source = ?ev.source,
                "收到会话标题更新事件"
            );
            effects.refresh_sessions = true;
        }
        EventMsg::SessionForked(ev) => {
            let label = ev
                .branch_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("branch");
            effects.refresh_sessions = true;
            effects.toasts.push(PendingToast::raw(
                ToastKind::Info,
                format!("已分叉新会话（{label}）"),
            ));
        }
        EventMsg::SteerQueued(ev) => {
            tracing::debug!(
                priority = ?ev.priority,
                item_count = ev.item_count,
                queue_depth = ev.queue_depth,
                "引导消息已入队"
            );
        }
        EventMsg::HookStarted(ev) => {
            tracing::debug!(
                call_id = %ev.call_id,
                hook = %ev.hook_name,
                event_kind = %ev.event_kind,
                "Hook 开始执行"
            );
        }
        EventMsg::HookFinished(ev) => {
            tracing::debug!(
                call_id = %ev.call_id,
                hook = %ev.hook_name,
                event_kind = %ev.event_kind,
                elapsed_ms = ev.elapsed_ms,
                outcome = %ev.outcome,
                "Hook 执行结束"
            );
        }
        EventMsg::HookInvocationRequest(_) | EventMsg::Custom(_) => {}
    }
    effects
}
