//! 会话级前端状态切片（与进程级全局镜像隔离，作为切换重置与后台托管的单一事实源）。

use zhuye_protocol::event_msg::{PluginsConfiguredEvent, TriedCredential, WorkspaceChangesEvent};

use crate::stores::aux_types::{
    BackgroundTaskMirror, PlanDraftState, PlanStepState, RoutingSnapshot, SubagentsState,
    is_background_task_active,
};
use crate::stores::types::{
    CompactionStats, ContextCompositionState, PendingApproval, PendingAskUser, PendingElicitation,
    PendingPlan, PendingQuestion, PlanDocState, SessionConfigMirror, TodoItemState, TokenState,
    Turn, TurnRunStatus, WorktreeIntent,
};

/// 严格属于单个会话的前端状态（切走时随会话托管，回首页/切新会话时整体原子复位）。
#[derive(Debug, Clone, Default)]
pub struct SessionState {
    pub(in crate::stores) loaded_session_id: Option<String>,
    pub(in crate::stores) started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub(in crate::stores) workspace: Option<String>,
    pub(in crate::stores) session_list_synced: bool,
    pub(in crate::stores) session: Option<SessionConfigMirror>,
    pub(in crate::stores) permission_mode: String,
    pub(in crate::stores) turns: Vec<Turn>,
    pub(in crate::stores) pending_approvals: Vec<PendingApproval>,
    pub(in crate::stores) pending_questions: Vec<PendingQuestion>,
    pub(in crate::stores) pending_ask_user: Vec<PendingAskUser>,
    pub(in crate::stores) pending_elicitations: Vec<PendingElicitation>,
    pub(in crate::stores) pending_plan: Option<PendingPlan>,
    pub(in crate::stores) plan: Option<PlanDocState>,
    pub(in crate::stores) plan_draft: Option<PlanDraftState>,
    pub(in crate::stores) plan_steps: Vec<PlanStepState>,
    pub(in crate::stores) todos: Vec<TodoItemState>,
    pub(in crate::stores) tokens: Option<TokenState>,
    pub(in crate::stores) context_window_size: Option<u32>,
    pub(in crate::stores) context_composition: Option<ContextCompositionState>,
    pub(in crate::stores) compactions: CompactionStats,
    pub(in crate::stores) last_error: Option<String>,
    pub(in crate::stores) worktree_intent: Option<WorktreeIntent>,
    pub(in crate::stores) goal_active: bool,
    /// 上一轮 `TurnComplete` 声明引擎已排入自动续跑（`goal-cont-*` / `bg-wake-*` / `sched-*`），
    /// 直到下一轮 `TurnStarted`、`TurnAborted` 或退出目标前保持为 `true`。
    pub(in crate::stores) awaiting_continuation: bool,
    /// 旧版 3 分片上限导致早期记录被删除时为 `true`，供顶栏提示用户早期上下文已不可追溯。
    pub(in crate::stores) history_truncated: bool,
    /// 未自动挂载时供 UI 展示「恢复并继续」的断电/报错 Goal 断点记录。
    pub(in crate::stores) recoverable_goal:
        Option<zhuye_desktop_host::services::sessions::PersistedGoalRecord>,
    pub(in crate::stores) subagents: SubagentsState,
    pub(in crate::stores) background_tasks: Vec<BackgroundTaskMirror>,
    pub(in crate::stores) last_routing: Option<RoutingSnapshot>,
    pub(in crate::stores) last_stream_error: Option<Vec<TriedCredential>>,
    pub(in crate::stores) workspace_changes: Vec<WorkspaceChangesEvent>,
    pub(in crate::stores) plugin_capabilities: Option<PluginsConfiguredEvent>,
    pub(in crate::stores) cache_warming: Option<zhuye_protocol::event_msg::CacheWarmingEvent>,
    pub(in crate::stores) stream_recovery: Option<zhuye_protocol::event_msg::StreamRecoveryEvent>,
    pub(in crate::stores) task_budget: Option<zhuye_protocol::event_msg::TaskBudgetSnapshotEvent>,
    /// SSH 远程会话连接/断线状态变更信号（驱动聊天页顶栏与断线恢复横幅实时刷新）。
    pub(in crate::stores) remote_status_rev: u64,
    /// 若该会话通过 SSH 远程连接运行，记录所属远程主机名。
    pub(in crate::stores) remote_host: Option<String>,
}

impl SessionState {
    /// 构造默认会话级状态（权限模式默认 `"auto"`）。
    pub fn new() -> Self {
        Self {
            permission_mode: "auto".to_string(),
            ..Self::default()
        }
    }

    /// 唯一权威重置路径：整体重建结构体，新增会话级字段由编译器强制自动清零。
    pub fn reset(&mut self, permission_mode: impl Into<String>) {
        *self = Self {
            permission_mode: permission_mode.into(),
            ..Self::default()
        };
    }

    /// 全部 5 类待决交互（审批 / 多选提问 / 自由输入 / MCP 征询 / 计划）总数。
    pub fn pending_interaction_count(&self) -> usize {
        self.pending_approvals.len()
            + self.pending_questions.len()
            + self.pending_ask_user.len()
            + self.pending_elicitations.len()
            + usize::from(self.pending_plan.is_some())
    }

    /// 是否存在任意待决交互（含 `pending_plan`）。
    pub fn has_pending_interaction(&self) -> bool {
        self.pending_interaction_count() > 0
    }

    /// 4 类阻塞表单接管门控（不含 `pending_plan`）总数。
    pub fn blocking_takeover_count(&self) -> usize {
        self.pending_approvals.len()
            + self.pending_questions.len()
            + self.pending_ask_user.len()
            + self.pending_elicitations.len()
    }

    /// 是否存在需要表单接管卡片覆盖输入框的待决项。
    pub fn has_blocking_takeover(&self) -> bool {
        self.blocking_takeover_count() > 0
    }

    /// 当前会话是否处于活跃运行态（存在流式 Turn 或活跃后台进程）。
    pub fn is_session_active(&self) -> bool {
        self.turns
            .iter()
            .any(|t| t.status == TurnRunStatus::Streaming)
            || self
                .background_tasks
                .iter()
                .any(|t| is_background_task_active(t.status))
    }

    /// 切回目标会话时，将后台托管快照中的实时门控、后台进程与未落盘态并入刚水合的会话。
    ///
    /// 保留已合并的 `turns`、`loaded_session_id` 与宿主机权威 `permission_mode` 不被旧快照覆盖。
    pub(in crate::stores) fn promote_background(&mut self, bg: SessionState) {
        let bg_active = bg.is_session_active();
        self.pending_approvals = bg.pending_approvals;
        self.pending_questions = bg.pending_questions;
        self.pending_ask_user = bg.pending_ask_user;
        self.pending_elicitations = bg.pending_elicitations;
        self.pending_plan = bg.pending_plan;
        self.background_tasks = bg.background_tasks;
        // 若后台存在更鲜的会话态（含清空 TodoWrite([])），以 bg 为准而非仅判非空。
        if !bg.todos.is_empty() || bg_active {
            self.todos = bg.todos;
        }
        if !bg.plan_steps.is_empty()
            && (self.plan_steps.is_empty()
                || self
                    .plan_steps
                    .iter()
                    .all(|s| s.plan_id.starts_with("md-plan")))
        {
            self.plan_steps = bg.plan_steps;
        }
        if let Some(bg_plan) = bg.plan {
            let take_bg = match self.plan.as_ref() {
                None => true,
                Some(cur_plan) => {
                    bg_plan.plan_id != cur_plan.plan_id || bg_plan.status != cur_plan.status
                }
            };
            if take_bg {
                self.plan = Some(bg_plan);
            }
        }
        if self.plan_draft.is_none() {
            self.plan_draft = bg.plan_draft;
        }
        if bg.tokens.is_some()
            && self.tokens.as_ref().is_none_or(|cur| {
                bg.tokens
                    .as_ref()
                    .is_some_and(|b| b.session_total >= cur.session_total)
            })
        {
            self.tokens = bg.tokens;
        }
        if bg.compactions.count > self.compactions.count {
            self.compactions = bg.compactions;
        }
        if !bg.subagents.feed.is_empty() || bg.subagents.last_status.is_some() {
            self.subagents = bg.subagents;
        }
        if self.last_error.is_none() {
            self.last_error = bg.last_error;
        }
        if self.last_routing.is_none() {
            self.last_routing = bg.last_routing;
        }
        if self.last_stream_error.is_none() {
            self.last_stream_error = bg.last_stream_error;
        }
        if bg.remote_status_rev > self.remote_status_rev {
            self.remote_status_rev = bg.remote_status_rev;
        }
        if self.session.is_none() {
            self.session = bg.session;
        }
        if self.started_at.is_none() {
            self.started_at = bg.started_at;
        }
        if self.workspace.is_none() {
            self.workspace = bg.workspace;
        }
        if self.context_window_size.is_none() {
            self.context_window_size = bg.context_window_size;
        }
        if self.context_composition.is_none() {
            self.context_composition = bg.context_composition;
        }
        if !bg.workspace_changes.is_empty() && self.workspace_changes.is_empty() {
            self.workspace_changes = bg.workspace_changes;
        }
        if self.plugin_capabilities.is_none() {
            self.plugin_capabilities = bg.plugin_capabilities;
        }
        if self.cache_warming.is_none() {
            self.cache_warming = bg.cache_warming;
        }
        if self.stream_recovery.is_none() {
            self.stream_recovery = bg.stream_recovery;
        }
        if self.task_budget.is_none() {
            self.task_budget = bg.task_budget;
        }
        if self.remote_host.is_none() {
            self.remote_host = bg.remote_host;
        }
        if bg.history_truncated {
            self.history_truncated = true;
        }
        if self.recoverable_goal.is_none() {
            self.recoverable_goal = bg.recoverable_goal;
        }
        if bg.awaiting_continuation {
            self.awaiting_continuation = true;
        }
    }
}
