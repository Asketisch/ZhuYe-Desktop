//! GPUI 前台核心 Agent 状态实体（整合协议事件流、后台切换、队列、自动压缩与 Failover）。

use std::time::Instant;

use gpui_kit::{Context, Global};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::PendingInteraction;
use zhuye_protocol::{Event, RolloutRecord, UserInputItem};

use crate::i18n::I18nState;
use crate::stores::agent_effects::is_any_window_active;
use crate::stores::background_sessions::BackgroundSessionsStore;
use crate::stores::event_gap::SessionSeqTracker;
use crate::stores::notify::{
    active_pending_interaction_count, notify_pending_attention, sync_dock_badge,
};
use crate::stores::pending_gates::{filter_stale_plan_request_gates, gates_to_synthetic_events};
use crate::stores::policy::{AutoCompactController, PlanFailoverController};
use crate::stores::preferences::PreferencesStore;
use crate::stores::queue::select_is_turn_running;
use crate::stores::reducer::reduce_event;
use crate::stores::replay::{
    plan_from_rollout, todos_from_rollout, tokens_from_rollout, turns_from_rollout,
    turns_from_rollout_values,
};
use crate::stores::types::{AgentState, CompactionStats, SubagentsState, Turn};

/// 挂载在 GPUI `App` 上的 [`AgentStore`] 实体句柄。
#[derive(Clone)]
pub struct AgentStoreHandle(pub gpui_kit::Entity<AgentStore>);

impl Global for AgentStoreHandle {}

/// 主前端状态模型：拥有当前前台 [`AgentState`]、后台会话缓存与全部领域策略控制器。
pub struct AgentStore {
    pub state: AgentState,
    pub background: BackgroundSessionsStore,
    pub goal_snapshot: Option<zhuye_goal::GoalState>,
    seq_tracker: SessionSeqTracker,
    pub(crate) auto_compact: AutoCompactController,
    pub(crate) failover: PlanFailoverController,
    pub(crate) active_turn_started_at: Option<(String, Instant)>,
    pub(crate) last_turn_notify_at: Option<Instant>,
    pub(crate) pending_permission_sync: bool,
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
            goal_snapshot: None,
            seq_tracker: SessionSeqTracker::new(),
            auto_compact: AutoCompactController::new(),
            failover: PlanFailoverController::new(),
            active_turn_started_at: None,
            last_turn_notify_at: None,
            pending_permission_sync: false,
        }
    }

    /// 批量消费前台协议事件（适配 8ms/120Hz delta 合批刷新）：只触发一次 `cx.notify()`。
    pub fn ingest_foreground_batch(
        &mut self,
        events: &[Event],
        had_lag_gap: bool,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let mut need_resync = had_lag_gap && self.seq_tracker.mark_lagged_resync();
        let mut combined_effects = Vec::new();
        let locale = I18nState::current_locale(cx);
        let prev_pending = self.pending_interaction_count();

        for event in events {
            if self.seq_tracker.observe(event) {
                need_resync = true;
            }
            if matches!(&event.msg, zhuye_protocol::EventMsg::TurnStarted(_)) {
                self.active_turn_started_at = Some((event.id.clone(), Instant::now()));
            }
            if matches!(
                &event.msg,
                zhuye_protocol::EventMsg::PermissionModeChanged(_)
            ) {
                self.pending_permission_sync = false;
            }
            let effects = reduce_event(&mut self.state, event);
            self.materialize_toasts(&effects.toasts, locale);
            combined_effects.push((event.msg.clone(), effects));
        }

        // 先驱动附属 side-effects，再统一发出单次通知。
        for (msg, effects) in combined_effects {
            self.dispatch_effects(msg, effects, agent, cx);
        }

        if let Some(snapshot) = agent.goal_snapshot() {
            self.state.goal_active = true;
            self.goal_snapshot = Some(snapshot);
        }

        let new_pending = self.pending_interaction_count();
        self.refresh_notifications_and_dock(prev_pending, new_pending, locale, cx);

        if need_resync && let Some(sid) = self.state.loaded_session_id.clone() {
            self.trigger_background_resync(sid, agent.clone(), cx);
        }

        cx.notify();
    }

    /// 消费来自后台通道的单个会话事件，并同步更新 Dock/未决徽标。
    pub fn ingest_background_event(
        &mut self,
        session_id: &str,
        event: &Event,
        cx: &mut Context<Self>,
    ) {
        if self.state.loaded_session_id.as_deref() == Some(session_id) {
            return;
        }
        let prev = self.background.total_pending_count();
        self.background.ingest(session_id, event);
        let next = self.background.total_pending_count();
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            let opts = prefs.snapshot().notify;
            let total = active_pending_interaction_count(&self.state, next);
            sync_dock_badge(&opts, total);
            if next > prev {
                let locale = I18nState::current_locale(cx);
                let focused = is_any_window_active(cx);
                notify_pending_attention(&format!("bg:{session_id}"), locale, &opts, focused, cx);
            }
        }
        cx.notify();
    }

    /// 切换并水合强类型 `RolloutRecord` 流（本地重放与 Gap 同步直通路径）。
    pub fn hydrate_session_typed(
        &mut self,
        session_id: String,
        typed_records: &[RolloutRecord],
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let (replayed_turns, compactions) = turns_from_rollout(typed_records);
        let plan = plan_from_rollout(typed_records);
        let todos = todos_from_rollout(typed_records);
        let tokens = tokens_from_rollout(typed_records);
        self.apply_hydrated_session(
            session_id,
            replayed_turns,
            compactions,
            plan,
            todos,
            tokens,
            agent,
            cx,
        );
    }

    /// 切换并水合 JSON 形态会话记录（兼容通道路径）。
    pub fn hydrate_session(
        &mut self,
        session_id: String,
        records: &[serde_json::Value],
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let (replayed_turns, compactions) = turns_from_rollout_values(records);
        let typed_records: Vec<RolloutRecord> = records
            .iter()
            .filter_map(|v| serde_json::from_value::<RolloutRecord>(v.clone()).ok())
            .collect();
        let plan = plan_from_rollout(&typed_records);
        let todos = todos_from_rollout(&typed_records);
        let tokens = tokens_from_rollout(&typed_records);
        self.apply_hydrated_session(
            session_id,
            replayed_turns,
            compactions,
            plan,
            todos,
            tokens,
            agent,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_hydrated_session(
        &mut self,
        session_id: String,
        replayed_turns: Vec<Turn>,
        compactions: CompactionStats,
        plan: Option<crate::stores::types::PlanDocState>,
        todos: Vec<crate::stores::types::TodoItemState>,
        tokens: Option<crate::stores::types::TokenState>,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        if let Some(prev_id) = self.state.loaded_session_id.clone()
            && prev_id != session_id
        {
            self.background.demote(&prev_id, &self.state);
        }

        let changed = self.state.loaded_session_id.as_deref() != Some(session_id.as_str());
        if changed {
            self.seq_tracker.reset();
        }

        let (merged_turns, scratch_opt) = self
            .background
            .merge_pending_into(&session_id, replayed_turns);

        self.state.turns = merged_turns;
        self.state.compactions = compactions;
        self.state.loaded_session_id = Some(session_id.clone());
        self.state.last_error = None;
        self.state.plan = plan;
        self.state.plan_draft = None;
        self.state.goal_active = false;
        self.goal_snapshot = agent.goal_snapshot();
        if let Some(g) = &self.goal_snapshot {
            self.state.goal_active = true;
            let _ = g;
        }
        self.state.subagents = SubagentsState::default();
        self.state.plan_steps.clear();
        self.state.todos = todos;
        if self.state.todos.is_empty()
            && let Some(p) = self.state.plan.as_ref()
        {
            crate::stores::reducer_helpers::sync_plan_steps_from_markdown(
                &mut self.state.plan_steps,
                &p.markdown,
            );
        }
        self.state.tokens = tokens;
        self.state.context_window_size = None;
        self.state.context_composition = None;

        if changed {
            self.state.pending_approvals.clear();
            self.state.pending_questions.clear();
            self.state.pending_ask_user.clear();
            self.state.pending_elicitations.clear();
            self.state.pending_plan = None;
            self.state.last_routing = None;
            self.state.worktree_intent = None;
            self.state.background_tasks.clear();
        }

        if let Some(scratch) = scratch_opt {
            self.state.pending_approvals = scratch.pending_approvals;
            self.state.pending_questions = scratch.pending_questions;
            self.state.pending_ask_user = scratch.pending_ask_user;
            self.state.pending_elicitations = scratch.pending_elicitations;
            self.state.pending_plan = scratch.pending_plan;
            self.state.background_tasks = scratch.background_tasks;
            if !scratch.todos.is_empty() {
                self.state.todos = scratch.todos;
            }
            if !scratch.permission_mode.is_empty() {
                self.state.permission_mode = scratch.permission_mode;
            }
        }

        self.seq_tracker.complete_resync();
        cx.notify();
    }

    /// 以引擎权威挂起交互快照补齐（reload/换绑不丢审批条）。
    pub fn hydrate_pending_gates(&mut self, gates: &[PendingInteraction], cx: &mut Context<Self>) {
        let mut known_ids: Vec<String> = self
            .state
            .pending_approvals
            .iter()
            .map(|a| a.id.clone())
            .chain(self.state.pending_questions.iter().map(|q| q.id.clone()))
            .chain(self.state.pending_ask_user.iter().map(|u| u.id.clone()))
            .collect();
        if let Some(p) = &self.state.pending_plan {
            known_ids.push(p.id.clone());
        }
        let effective = filter_stale_plan_request_gates(gates, &self.state.permission_mode);
        let owned: Vec<PendingInteraction> = effective.into_iter().cloned().collect();
        for msg in gates_to_synthetic_events(&owned, &known_ids) {
            let _ = reduce_event(&mut self.state, &Event::new("", msg));
        }
        cx.notify();
    }

    /// 回到新建草稿首页前将运行中的旧会话托管至后台，再复位当前视图投影。
    pub fn clear_to_home(&mut self, cx: &mut Context<Self>) {
        if let Some(sid) = self.state.loaded_session_id.clone() {
            self.background.demote(&sid, &self.state);
        }
        self.seq_tracker.reset();
        self.state.turns.clear();
        self.state.loaded_session_id = None;
        self.state.pending_approvals.clear();
        self.state.pending_questions.clear();
        self.state.pending_ask_user.clear();
        self.state.pending_elicitations.clear();
        self.state.pending_plan = None;
        self.state.plan = None;
        self.state.plan_draft = None;
        self.state.worktree_intent = None;
        self.state.session = None;
        self.state.tokens = None;
        self.state.context_window_size = None;
        self.state.context_composition = None;
        self.state.compactions = CompactionStats::default();
        self.state.last_routing = None;
        self.state.subagents = SubagentsState::default();
        self.state.plan_steps.clear();
        self.state.todos.clear();
        self.state.goal_active = false;
        self.state.background_tasks.clear();
        self.goal_snapshot = None;
        cx.notify();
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
        if select_is_turn_running(&self.state) {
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

    /// 中断当前运行中回合或指定子代理。
    pub fn interrupt(&mut self, child_id: Option<String>, agent: MinimalAgent) {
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
        let before = self.state.background_tasks.len();
        self.state.background_tasks.retain(|t| {
            if crate::stores::aux_types::is_background_task_active(t.status) {
                return true;
            }
            match task_id {
                Some(id) => t.task_id != id,
                None => false,
            }
        });
        if self.state.background_tasks.len() != before {
            cx.notify();
        }
    }
}
