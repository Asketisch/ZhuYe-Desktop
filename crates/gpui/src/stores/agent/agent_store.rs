//! GPUI 前台核心 Agent 状态实体（整合协议事件流、后台切换、队列、自动压缩与 Failover）。

use std::time::Instant;

use gpui_kit::{Context, Global};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::PendingInteraction;
use zhuye_protocol::{Event, RolloutRecord, UserInputItem};

use crate::stores::background_sessions::BackgroundSessionsStore;
use crate::stores::event_gap::SessionSeqTracker;
use crate::stores::failover::PlanFailoverController;
use crate::stores::pending_gates::{filter_stale_plan_request_gates, gates_to_synthetic_events};
use crate::stores::policy::AutoCompactController;
use crate::stores::queue::select_should_auto_enqueue_submit;
use crate::stores::reducer::reduce_event;
use crate::stores::replay::{
    plan_from_rollout, todos_from_rollout, tokens_from_rollout, turns_from_rollout_with_live,
};
use crate::stores::types::{AgentState, CompactionStats, Turn};

/// 挂载在 GPUI `App` 上的 [`AgentStore`] 实体句柄。
#[derive(Clone)]
pub struct AgentStoreHandle(pub gpui_kit::Entity<AgentStore>);

impl Global for AgentStoreHandle {}

/// 主前端状态模型：拥有当前前台 [`AgentState`]、后台会话缓存与全部领域策略控制器。
pub struct AgentStore {
    pub(in crate::stores) state: AgentState,
    pub(in crate::stores) background: BackgroundSessionsStore,
    pub(in crate::stores) binding_target_sid: Option<String>,
    pub(in crate::stores) goal_snapshot: Option<zhuye_protocol::GoalState>,
    pub(in crate::stores) seq_tracker: SessionSeqTracker,
    pub(crate) auto_compact: AutoCompactController,
    pub(crate) failover: PlanFailoverController,
    pub(crate) active_turn_started_at: Option<(String, Instant)>,
    pub(crate) last_turn_notify_at: Option<Instant>,
    pub(crate) pending_permission_sync: bool,
    pub(crate) dock_badge_synced: bool,
    /// 工作区异步切换期间的目标 `(remote_host, ws_path)`，防止首帧误显「未选择工作区」或首条消息采样成 `Some("")`。
    pub(crate) pending_workspace_target: Option<(Option<String>, String)>,
    /// 工作区切换过渡代际，避免快速连切 A→B 时先完成的 A 清除 B 的目标。
    pub(crate) pending_workspace_gen: u64,
    /// 后台重同步请求代际，避免 A→B→A 快速切换时旧 A 快照覆写新状态。
    pub(in crate::stores) resync_gen: u64,
}

impl Default for AgentStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentStore {
    pub fn new() -> Self {
        Self {
            state: AgentState::new(),
            background: BackgroundSessionsStore::new(),
            binding_target_sid: None,
            goal_snapshot: None,
            seq_tracker: SessionSeqTracker::new(),
            auto_compact: AutoCompactController::new(),
            failover: PlanFailoverController::new(),
            active_turn_started_at: None,
            last_turn_notify_at: None,
            pending_permission_sync: false,
            dock_badge_synced: false,
            pending_workspace_target: None,
            pending_workspace_gen: 0,
            resync_gen: 0,
        }
    }

    /// 原子完成会话切换：一次性执行后台托管恢复、状态水合、挂起门控补齐与策略同步。
    pub fn complete_session_bind(
        &mut self,
        session_id: String,
        out: services::sessions::BindSessionOutput,
        records: &[RolloutRecord],
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.binding_target_sid = None;
        let recoverable_goal = out.recoverable_goal.clone();
        self.hydrate_from_rollout_records(
            session_id.clone(),
            records,
            Some(&out.permission_mode),
            out.live_running,
            out.in_flight_preview.as_ref(),
            agent,
        );
        if !self.state.current.goal_active {
            self.state.current.recoverable_goal = recoverable_goal;
        }
        if !out.pending_gates.is_empty() {
            self.apply_pending_gates(&out.pending_gates);
        }
        self.sync_new_session_policies(&session_id, !records.is_empty(), agent, cx);
        if agent.foreground_remote_session().as_deref() == Some(session_id.as_str())
            && let Some((host, cwd)) = agent
                .foreground_remote_workspace()
                .or_else(|| agent.remote_session_workspace(&session_id))
        {
            self.state.current.remote_host = Some(host);
            if self
                .state
                .current
                .workspace
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                self.state.current.workspace = Some(cwd);
            }
        }
        if agent.is_install_done() && agent.thread_workspace().is_some() {
            // 绑定到运行中/可恢复会话时顺手拉取一次 SubagentStatus 快照，避免重开会话漏显示运行中子代理。
            let agent_clone = agent.clone();
            agent.spawn_task(async move {
                let _ = services::agent::query_subagents(&agent_clone, None).await;
            });
        }
        cx.notify();
    }

    /// 切换并水合强类型 `RolloutRecord` 流（Gap 同步与无绑定输出直通路径）。
    pub fn hydrate_session_typed(
        &mut self,
        session_id: String,
        typed_records: &[RolloutRecord],
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.hydrate_from_rollout_records(session_id, typed_records, None, false, None, agent);
        cx.notify();
    }

    fn hydrate_from_rollout_records(
        &mut self,
        session_id: String,
        records: &[RolloutRecord],
        authoritative_perm_mode: Option<&str>,
        remote_running: bool,
        in_flight_preview: Option<&serde_json::Value>,
        agent: &MinimalAgent,
    ) {
        let host_running = zhuye_protocol::ThreadId::parse_str(&session_id)
            .ok()
            .is_some_and(|tid| agent.is_session_running(tid))
            || remote_running;
        let (mut replayed_turns, compactions) = turns_from_rollout_with_live(records, host_running);
        if let Some(preview) = in_flight_preview {
            append_in_flight_preview_turn(&mut replayed_turns, preview);
        }
        let history_truncated = crate::stores::replay::replay_reconcile::detect_truncated_history(
            records,
            &replayed_turns,
        );
        let plan = plan_from_rollout(records);
        let todos = todos_from_rollout(records);
        let tokens = tokens_from_rollout(records);
        let has_turns = !replayed_turns.is_empty();
        self.apply_hydrated_session_inner(
            session_id,
            replayed_turns,
            compactions,
            plan,
            todos,
            tokens,
            authoritative_perm_mode,
            remote_running,
            agent,
        );
        self.state.current.history_truncated |= history_truncated;
        crate::stores::agent_effects::sync_session_meta_from_records(
            &mut self.state.current,
            records,
            has_turns,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_hydrated_session_inner(
        &mut self,
        session_id: String,
        replayed_turns: Vec<Turn>,
        compactions: CompactionStats,
        plan: Option<crate::stores::types::PlanDocState>,
        todos: Vec<crate::stores::types::TodoItemState>,
        tokens: Option<crate::stores::types::TokenState>,
        authoritative_perm_mode: Option<&str>,
        remote_running: bool,
        agent: &MinimalAgent,
    ) {
        if let Some(prev_id) = self.state.current.loaded_session_id.clone()
            && prev_id != session_id
        {
            self.background.demote(&prev_id, &self.state.current);
        }

        let changed = self.state.current.loaded_session_id.as_deref() != Some(session_id.as_str());
        if changed {
            self.seq_tracker.reset();
            let keep_mode = authoritative_perm_mode
                .map(str::to_string)
                .unwrap_or_else(|| self.state.current.permission_mode.clone());
            self.state.current.reset(keep_mode);
        } else if let Some(mode) = authoritative_perm_mode {
            self.state.current.permission_mode = mode.to_string();
        }

        let (merged_turns, bg_opt) = if changed {
            self.background
                .merge_pending_into(&session_id, replayed_turns)
        } else {
            // 修复原因/依据：前台会话重同步不在 background 表内，此前直接用磁盘回放覆写 cur.turns，
            // 会丢失未落盘 delta 并把 Turn.id 从 Submission.id 改成 rollout TurnId 导致后续 delta 分裂新回合。
            let merged = crate::stores::background_sessions::merge_turns_preserving_live(
                replayed_turns,
                &self.state.current.turns,
            );
            (merged, None)
        };

        let cur = &mut self.state.current;
        cur.turns = merged_turns;
        cur.loaded_session_id = Some(session_id);
        if changed {
            cur.compactions = compactions;
            cur.last_error = None;
            cur.plan = plan;
            cur.plan_draft = None;
            cur.goal_active = false;
            cur.history_truncated = false;
            cur.recoverable_goal = None;
            cur.plan_steps.clear();
            cur.todos = todos;
            cur.tokens = tokens;
        } else {
            // 修复原因/依据：同会话 LagGap 重同步补漏不得清空实时 plan_draft/plan_steps/未落盘压缩统计/错误态与 legacy_interrupted 断点。
            if compactions.count > cur.compactions.count {
                cur.compactions = compactions;
            }
            if cur.plan.is_none() {
                cur.plan = plan;
            }
            if cur.todos.is_empty() && !todos.is_empty() {
                cur.todos = todos;
            }
            if cur.tokens.is_none()
                || tokens
                    .as_ref()
                    .zip(cur.tokens.as_ref())
                    .is_some_and(|(disk, live)| disk.session_total >= live.session_total)
            {
                if tokens.is_some() {
                    cur.tokens = tokens;
                }
            }
            if cur
                .recoverable_goal
                .as_ref()
                .and_then(|r| r.stop_code.as_deref())
                != Some("legacy_interrupted")
            {
                cur.recoverable_goal = None;
            }
        }
        if cur.plan_steps.is_empty()
            && cur.todos.is_empty()
            && let Some(p) = cur.plan.as_ref()
        {
            crate::stores::reducer::sync_plan_steps_from_markdown(&mut cur.plan_steps, &p.markdown);
        }

        if let Some(bg) = bg_opt {
            cur.promote_background(bg);
        }
        let host_running = cur
            .loaded_session_id
            .as_deref()
            .and_then(|s| zhuye_protocol::ThreadId::parse_str(s).ok())
            .is_some_and(|tid| agent.is_session_running(tid))
            || remote_running;
        if host_running
            && !cur.is_session_active()
            && let Some(last) = cur.turns.last_mut()
            && last.status == crate::stores::types::TurnRunStatus::Done
        {
            last.status = crate::stores::types::TurnRunStatus::Streaming;
        }
        if let Some(mode) = authoritative_perm_mode {
            cur.permission_mode = mode.to_string();
        }

        self.sync_goal_snapshot_for_window(agent, true);
        self.seq_tracker.complete_resync();
    }

    fn apply_pending_gates(&mut self, gates: &[PendingInteraction]) {
        let mut known_ids: Vec<String> = self
            .state
            .current
            .pending_approvals
            .iter()
            .map(|a| a.id.clone())
            .chain(
                self.state
                    .current
                    .pending_questions
                    .iter()
                    .map(|q| q.id.clone()),
            )
            .chain(
                self.state
                    .current
                    .pending_ask_user
                    .iter()
                    .map(|u| u.id.clone()),
            )
            .chain(
                self.state
                    .current
                    .pending_elicitations
                    .iter()
                    .map(|e| e.id.clone()),
            )
            .collect();
        if let Some(p) = &self.state.current.pending_plan {
            known_ids.push(p.id.clone());
        }
        let effective = filter_stale_plan_request_gates(gates, &self.state.current.permission_mode);
        let owned: Vec<PendingInteraction> = effective.into_iter().cloned().collect();
        for msg in gates_to_synthetic_events(&owned, &known_ids) {
            let _ = reduce_event(&mut self.state, &Event::new("", msg));
        }
    }

    /// 构建用户提交并推入流式 Turn + 发送至后台宿主机执行。
    pub fn submit_user_input(
        &mut self,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.submit_configured(
            preview,
            items,
            workspace,
            source_command,
            false,
            None,
            agent,
            cx,
        );
    }

    /// 以 Goal 模式发起一轮任务（建绑会话并先挂载目标自校验器，再投递首轮目标消息）。
    pub fn submit_goal_task(
        &mut self,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let goal = preview.clone();
        self.submit_configured(
            preview,
            items,
            workspace,
            source_command,
            false,
            Some(goal),
            agent,
            cx,
        );
    }

    /// 统一配置提交入口（普通消息 / `/plan <任务>` / `/goal <目标>` 共用队列与自动建绑流水线）。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_configured(
        &mut self,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        sync_prefs_even_if_bound: bool,
        pre_submit_goal: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        if select_should_auto_enqueue_submit(&self.state) {
            crate::stores::queue::enqueue_message(&mut self.state, preview, items, workspace);
            cx.notify();
            return;
        }
        self.dispatch_submission_with_options(
            preview,
            items,
            workspace,
            source_command,
            sync_prefs_even_if_bound,
            pre_submit_goal,
            agent,
            cx,
        );
    }

    /// 立即向引擎投递一轮 `Op::UserInput`（无绑定会话时自动预分配并异步 `bind_session`）。
    pub fn dispatch_submission_now(
        &mut self,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_submission_with_options(
            preview,
            items,
            workspace,
            source_command,
            false,
            None,
            agent,
            cx,
        );
    }

    /// 中断当前运行中回合或指定子代理（主会话中断同时清除自动续跑等待态）。
    pub fn interrupt(&mut self, child_id: Option<String>, agent: MinimalAgent) {
        if child_id.is_none() {
            self.state.current.awaiting_continuation = false;
        }
        agent.clone().spawn_task(async move {
            let _ = services::agent::interrupt(&agent, child_id).await;
        });
    }

    /// 主动终止指定后台进程/命令任务。
    pub fn kill_background_task(&mut self, task_id: String, agent: MinimalAgent) {
        agent.clone().spawn_task(async move {
            let _ = services::agent::kill_background_task(&agent, task_id).await;
        });
    }

    /// 从当前状态中移除已结束的后台任务条（传入 `Some(id)` 删除单条，否则清空所有终态项）。
    pub fn dismiss_finished_background_tasks(
        &mut self,
        task_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let before = self.state.current.background_tasks.len();
        self.state.current.background_tasks.retain(|t| {
            if crate::stores::aux_types::is_background_task_active(t.status) {
                return true;
            }
            match task_id {
                Some(id) => t.task_id != id,
                None => false,
            }
        });
        if self.state.current.background_tasks.len() != before {
            cx.notify();
        }
    }
}

/// 将对端会话快照的 `in_flight_preview` 合并进回放回合尾部，让中途接入立即可见进行中输出与工具调用。
fn append_in_flight_preview_turn(turns: &mut Vec<Turn>, preview: &serde_json::Value) {
    let user_text = preview
        .get("user_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let thinking_text = preview
        .get("thinking_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let assistant_text = preview
        .get("assistant_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let tool_calls = preview
        .get("tool_calls")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if user_text.is_empty()
        && thinking_text.is_empty()
        && assistant_text.is_empty()
        && tool_calls.is_empty()
    {
        return;
    }

    let mut items = Vec::new();
    if !user_text.is_empty() {
        let already_in_last = turns.last().is_some_and(|t| {
            t.items.iter().any(|it| match it {
                crate::stores::types::TurnItem::UserText { text } => text.trim() == user_text,
                _ => false,
            })
        });
        if !already_in_last {
            items.push(crate::stores::types::TurnItem::UserText {
                text: user_text.to_string(),
            });
        }
    }
    if !thinking_text.is_empty() {
        items.push(crate::stores::types::TurnItem::Thinking {
            text: thinking_text.to_string(),
            variant: zhuye_protocol::ThinkingDeltaKind::Raw,
            started_at: None,
            ended_at: None,
        });
    }
    for tc in tool_calls {
        let call_id = tc
            .get("call_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let tool_name = tc
            .get("tool_name")
            .and_then(|v| v.as_str())
            .unwrap_or("tool")
            .to_string();
        let done = tc.get("done").and_then(|v| v.as_bool()).unwrap_or(false);
        let is_error = tc
            .get("is_error")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let status = if !done {
            crate::stores::types::ToolCallStatus::Running
        } else if is_error {
            crate::stores::types::ToolCallStatus::Error
        } else {
            crate::stores::types::ToolCallStatus::Done
        };
        items.push(crate::stores::types::TurnItem::ToolCall {
            tool_name,
            args_summary: String::new(),
            call_id,
            status,
            child_id: None,
            args_stream: None,
            output_stream: None,
        });
    }
    if !assistant_text.is_empty() {
        items.push(crate::stores::types::TurnItem::AssistantText {
            text: assistant_text.to_string(),
            streaming: true,
        });
    }
    if items.is_empty() {
        return;
    }

    if let Some(last) = turns.last_mut()
        && last.status == crate::stores::types::TurnRunStatus::Streaming
    {
        for it in items {
            let dup = match &it {
                crate::stores::types::TurnItem::ToolCall { call_id, .. } if !call_id.is_empty() => {
                    last.items.iter().any(|old| match old {
                        crate::stores::types::TurnItem::ToolCall {
                            call_id: old_id, ..
                        } => old_id == call_id,
                        _ => false,
                    })
                }
                crate::stores::types::TurnItem::AssistantText { text, .. } => {
                    last.items.iter().any(|old| match old {
                        crate::stores::types::TurnItem::AssistantText { text: old_t, .. } => {
                            old_t.trim() == text.trim()
                        }
                        _ => false,
                    })
                }
                crate::stores::types::TurnItem::Thinking { text, .. } => {
                    last.items.iter().any(|old| match old {
                        crate::stores::types::TurnItem::Thinking { text: old_t, .. } => {
                            old_t.trim() == text.trim()
                        }
                        _ => false,
                    })
                }
                _ => false,
            };
            if !dup {
                last.items.push(it);
            }
        }
    } else {
        turns.push(Turn {
            id: "remote-in-flight".to_string(),
            rollout_id: None,
            items,
            status: crate::stores::types::TurnRunStatus::Streaming,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
        });
    }
}
