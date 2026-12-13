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
use crate::stores::policy::read_permission_preference;
use crate::stores::policy::{AutoCompactController, PlanFailoverController};
use crate::stores::preferences::PreferencesStore;
use crate::stores::queue::select_is_turn_running;
use crate::stores::reducer::reduce_event;
use crate::stores::replay::{
    plan_from_rollout, todos_from_rollout, tokens_from_rollout, turns_from_rollout,
};
use crate::stores::types::{AgentState, CompactionStats, SubagentsState, Turn};

/// 挂载在 GPUI `App` 上的 [`AgentStore`] 实体句柄。
#[derive(Clone)]
pub struct AgentStoreHandle(pub gpui_kit::Entity<AgentStore>);

impl Global for AgentStoreHandle {}

/// 主前端状态模型：拥有当前前台 [`AgentState`]、后台会话缓存与全部领域策略控制器。
pub struct AgentStore {
    pub(in crate::stores) state: AgentState,
    pub(in crate::stores) background: BackgroundSessionsStore,
    pub(in crate::stores) goal_snapshot: Option<zhuye_protocol::GoalState>,
    seq_tracker: SessionSeqTracker,
    pub(crate) auto_compact: AutoCompactController,
    pub(crate) failover: PlanFailoverController,
    pub(crate) active_turn_started_at: Option<(String, Instant)>,
    pub(crate) last_turn_notify_at: Option<Instant>,
    pub(crate) pending_permission_sync: bool,
    pub(crate) dock_badge_synced: bool,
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
            dock_badge_synced: false,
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
        let mut combined_effects: Vec<(bool, _)> = Vec::new();
        let locale = I18nState::current_locale(cx);
        let prev_pending = self.pending_interaction_count();

        let mut should_refresh_goal = false;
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
            if crate::stores::agent_effects::is_goal_refresh_event(&event.msg) {
                should_refresh_goal = true;
            }
            let is_turn_complete = matches!(&event.msg, zhuye_protocol::EventMsg::TurnComplete(_));
            let effects = reduce_event(&mut self.state, event);
            self.materialize_toasts(&effects.toasts, locale);
            combined_effects.push((is_turn_complete, effects));
        }

        // 先驱动附属 side-effects，再统一发出单次通知（避免流式批内克隆完整 EventMsg）。
        for (is_turn_complete, effects) in combined_effects {
            self.dispatch_effects(is_turn_complete, effects, agent, cx);
        }

        match agent.goal_snapshot() {
            Some(snapshot) => {
                self.state.current.goal_active = true;
                self.goal_snapshot = Some(snapshot);
            }
            None if should_refresh_goal || self.goal_snapshot.is_some() => {
                self.state.current.goal_active = false;
                self.goal_snapshot = None;
            }
            None => {}
        }

        let new_pending = self.pending_interaction_count();
        self.refresh_notifications_and_dock(prev_pending, new_pending, locale, cx);
        self.maybe_refresh_sessions_for_foreground_batch(events, cx);

        if need_resync && let Some(sid) = self.state.current.loaded_session_id.clone() {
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
        if self.state.current.loaded_session_id.as_deref() == Some(session_id) {
            return;
        }
        let prev = self.background.total_pending_count();
        self.background.ingest(session_id, event);
        self.maybe_refresh_sessions_for_background_event(session_id, event, cx);
        let next = self.background.total_pending_count();
        if next != prev || !self.dock_badge_synced {
            if let Some(opts) = cx
                .try_global::<PreferencesStore>()
                .map(|p| p.read(|d| d.notify))
            {
                let total = active_pending_interaction_count(&self.state, next);
                sync_dock_badge(&opts, total);
                self.dock_badge_synced = true;
                if next > prev {
                    let locale = I18nState::current_locale(cx);
                    let focused = is_any_window_active(cx);
                    notify_pending_attention(
                        &format!("bg:{session_id}"),
                        locale,
                        &opts,
                        focused,
                        cx,
                    );
                }
            }
        }
        cx.notify();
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
        self.hydrate_from_rollout_records(
            session_id.clone(),
            records,
            Some(&out.permission_mode),
            agent,
        );
        if !out.pending_gates.is_empty() {
            self.apply_pending_gates(&out.pending_gates);
        }
        self.sync_new_session_policies(&session_id, !records.is_empty(), agent, cx);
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
        self.hydrate_from_rollout_records(session_id, typed_records, None, agent);
        cx.notify();
    }

    fn hydrate_from_rollout_records(
        &mut self,
        session_id: String,
        records: &[RolloutRecord],
        authoritative_perm_mode: Option<&str>,
        agent: &MinimalAgent,
    ) {
        let (replayed_turns, compactions) = turns_from_rollout(records);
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
            agent,
        );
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

        let (merged_turns, bg_opt) = self
            .background
            .merge_pending_into(&session_id, replayed_turns);

        let cur = &mut self.state.current;
        cur.turns = merged_turns;
        cur.compactions = compactions;
        cur.loaded_session_id = Some(session_id);
        cur.last_error = None;
        cur.plan = plan;
        cur.plan_draft = None;
        cur.goal_active = false;
        self.goal_snapshot = agent.goal_snapshot();
        if self.goal_snapshot.is_some() {
            cur.goal_active = true;
        }
        cur.subagents = SubagentsState::default();
        cur.plan_steps.clear();
        cur.todos = todos;
        if cur.todos.is_empty()
            && let Some(p) = cur.plan.as_ref()
        {
            crate::stores::reducer::sync_plan_steps_from_markdown(&mut cur.plan_steps, &p.markdown);
        }
        cur.tokens = tokens;
        cur.context_window_size = None;
        cur.context_composition = None;

        if let Some(bg) = bg_opt {
            cur.promote_background(bg);
        }
        if let Some(mode) = authoritative_perm_mode {
            cur.permission_mode = mode.to_string();
        }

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

    /// 回到新建草稿首页 / 开始切会话前：单次托管活跃或待决旧会话，并通过 `SessionState::reset` 整体清零。
    pub fn clear_to_home(&mut self, cx: &mut Context<Self>) {
        if let Some(sid) = self.state.current.loaded_session_id.clone() {
            self.background.demote(&sid, &self.state.current);
        }
        self.seq_tracker.reset();
        let next_mode = cx
            .try_global::<PreferencesStore>()
            .and_then(|p| read_permission_preference(p, None))
            .unwrap_or_else(|| "auto".to_string());
        self.state.current.reset(next_mode);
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
