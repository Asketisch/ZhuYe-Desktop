//! `AgentState` 只读访问器、轻量渲染投影与测试夹具注入接口。

use zhuye_protocol::event_msg::{
    GuardStatsEvent, PluginsConfiguredEvent, TriedCredential, WorkspaceChangesEvent,
};

use crate::stores::aux_types::{
    BackgroundTaskMirror, CollabSession, LoadedPluginInfo, LspServerEntry, McpInvocationEntry,
    McpServerEntry, PlanDraftState, PlanFailoverBanner, PlanStepState, PromptState, QueuedMessage,
    RoutingSnapshot, SubagentsState, Toast,
};
use crate::stores::types::{
    AgentState, CompactionStats, ContextCompositionState, PendingApproval, PendingAskUser,
    PendingElicitation, PendingPlan, PendingQuestion, PlanDocState, SessionConfigMirror,
    TodoItemState, TokenState, Turn, WorktreeIntent,
};

/// `TakeoversView` 单项轻量渲染投影（仅克隆首条挂起交互，零 `turns` 拷贝）。
#[derive(Debug, Clone)]
pub enum PendingTakeover {
    Approval(PendingApproval),
    Question(PendingQuestion),
    AskUser(PendingAskUser),
    Elicitation(PendingElicitation),
    Plan,
}

/// `InboxOverlay` 轻量渲染投影（仅克隆待决项与 Toast，零 `turns` 拷贝）。
#[derive(Debug, Clone, Default)]
pub struct InboxSnapshot {
    pub pending_approvals: Vec<PendingApproval>,
    pub pending_questions: Vec<PendingQuestion>,
    pub pending_ask_user: Vec<PendingAskUser>,
    pub pending_elicitations: Vec<PendingElicitation>,
    pub pending_plan: Option<PendingPlan>,
    pub toasts: Vec<Toast>,
    pub has_pending_interaction: bool,
}

impl AgentState {
    /// 只读访问当前会话的 Turn 时间线。
    pub fn turns(&self) -> &[Turn] {
        &self.current.turns
    }

    /// 当前会话配置镜像（`SessionConfigured`）。
    pub fn session(&self) -> Option<&SessionConfigMirror> {
        self.current.session.as_ref()
    }

    /// 当前权限模式线格式（如 `"auto"` / `"prompt"` / `"plan"`）。
    pub fn permission_mode(&self) -> &str {
        &self.current.permission_mode
    }

    /// 挂起中的工具/Hook 审批条目。
    pub fn pending_approvals(&self) -> &[PendingApproval] {
        &self.current.pending_approvals
    }

    /// 挂起中的结构化多选提问条目。
    pub fn pending_questions(&self) -> &[PendingQuestion] {
        &self.current.pending_questions
    }

    /// 挂起中的自由文本询问条目。
    pub fn pending_ask_user(&self) -> &[PendingAskUser] {
        &self.current.pending_ask_user
    }

    /// 挂起中的 MCP Elicitation 条目。
    pub fn pending_elicitations(&self) -> &[PendingElicitation] {
        &self.current.pending_elicitations
    }

    /// 挂起中的计划模式请求或终稿审批条目。
    pub fn pending_plan(&self) -> Option<&PendingPlan> {
        self.current.pending_plan.as_ref()
    }

    /// 当前计划终稿状态。
    pub fn plan(&self) -> Option<&PlanDocState> {
        self.current.plan.as_ref()
    }

    /// 当前计划实时草稿状态。
    pub fn plan_draft(&self) -> Option<&PlanDraftState> {
        self.current.plan_draft.as_ref()
    }

    /// 当前计划步骤进度清单。
    pub fn plan_steps(&self) -> &[PlanStepState] {
        &self.current.plan_steps
    }

    /// 当前 TodoWrite 待办清单。
    pub fn todos(&self) -> &[TodoItemState] {
        &self.current.todos
    }

    /// 当前会话累计 Token 统计。
    pub fn tokens(&self) -> Option<&TokenState> {
        self.current.tokens.as_ref()
    }

    /// 当前会话上下文窗口上限。
    pub fn context_window_size(&self) -> Option<u32> {
        self.current.context_window_size
    }

    /// 当前上下文组成快照。
    pub fn context_composition(&self) -> Option<&ContextCompositionState> {
        self.current.context_composition.as_ref()
    }

    /// 当前会话压缩聚合统计。
    pub fn compactions(&self) -> &CompactionStats {
        &self.current.compactions
    }

    /// 最近一次提示词缓存保温状态快照（`CacheWarming`）。
    pub fn cache_warming(&self) -> Option<&zhuye_protocol::event_msg::CacheWarmingEvent> {
        self.current.cache_warming.as_ref()
    }

    /// 最近一次流锚点恢复诊断事件（`StreamRecovery*`）。
    pub fn stream_recovery(&self) -> Option<&zhuye_protocol::event_msg::StreamRecoveryEvent> {
        self.current.stream_recovery.as_ref()
    }

    /// 最近一次任务树预算账本快照（`TaskBudgetSnapshot`）。
    pub fn task_budget(&self) -> Option<&zhuye_protocol::event_msg::TaskBudgetSnapshotEvent> {
        self.current.task_budget.as_ref()
    }

    /// SSH 远程连接状态版本号。
    pub fn remote_status_rev(&self) -> u64 {
        self.current.remote_status_rev
    }

    /// 最近一次会话级错误文案。
    pub fn last_error(&self) -> Option<&str> {
        self.current.last_error.as_deref()
    }

    /// 当前已加载/绑定的会话 ID。
    pub fn loaded_session_id(&self) -> Option<&str> {
        self.current.loaded_session_id.as_deref()
    }

    /// 新会话首条提交前设定的隔离 worktree 意图。
    pub fn worktree_intent(&self) -> Option<&WorktreeIntent> {
        self.current.worktree_intent.as_ref()
    }

    /// 当前会话是否处于 Goal 模式。
    pub fn goal_active(&self) -> bool {
        self.current.goal_active
    }

    /// 引擎在最近一轮 `TurnComplete` 中是否声明仍有自动续跑等待执行。
    pub fn awaiting_continuation(&self) -> bool {
        self.current.awaiting_continuation
    }

    /// 历史早期分片因旧版滚动保留上限丢失时的截断提示标记。
    pub fn history_truncated(&self) -> bool {
        self.current.history_truncated
    }

    /// 未自动激活但可人工一键恢复的 Goal 断点状态（旧版回退提取或暂停/失败侧车）。
    pub fn recoverable_goal(
        &self,
    ) -> Option<&zhuye_desktop_host::services::sessions::PersistedGoalRecord> {
        self.current.recoverable_goal.as_ref()
    }

    /// 当前会话子代理进度与状态总览。
    pub fn subagents(&self) -> &SubagentsState {
        &self.current.subagents
    }

    /// 当前会话关联后台进程/命令任务镜像。
    pub fn background_tasks(&self) -> &[BackgroundTaskMirror] {
        &self.current.background_tasks
    }

    /// 最近一次路由事件快照。
    pub fn last_routing(&self) -> Option<&RoutingSnapshot> {
        self.current.last_routing.as_ref()
    }

    /// 最近一次流式重试凭据错误列表。
    pub fn last_stream_error(&self) -> Option<&[TriedCredential]> {
        self.current.last_stream_error.as_deref()
    }

    /// 各回合工作区变更交付物清单（按收到顺序，同 `turn_id` 幂等覆盖）。
    pub fn workspace_changes(&self) -> &[WorkspaceChangesEvent] {
        &self.current.workspace_changes
    }

    /// 按回合标识（`turn.id` 或 `rollout_id`）查找对应工作区变更交付物。
    pub fn workspace_changes_for_turn(
        &self,
        turn_id: &str,
        rollout_id: Option<&str>,
    ) -> Option<&WorkspaceChangesEvent> {
        self.current.workspace_changes.iter().rev().find(|ev| {
            let tid = ev.turn_id.to_string();
            tid == turn_id || rollout_id.is_some_and(|rid| rid == tid)
        })
    }

    /// 最近一次工作区变更交付物摘要。
    pub fn latest_workspace_changes(&self) -> Option<&WorkspaceChangesEvent> {
        self.current.workspace_changes.last()
    }

    /// 当前会话生效的插件能力与装配档位快照（`PluginsConfigured` / `PluginState`）。
    pub fn plugin_capabilities(&self) -> Option<&PluginsConfiguredEvent> {
        self.current.plugin_capabilities.as_ref()
    }

    /// 跨会话排队待发送消息列表。
    pub fn queued_messages(&self) -> &[QueuedMessage] {
        &self.queued_messages
    }

    /// 已挂载 MCP server 状态列表。
    pub fn mcp_servers(&self) -> &[McpServerEntry] {
        &self.mcp_servers
    }

    /// 已挂载 LSP server 状态列表。
    pub fn lsp_servers(&self) -> &[LspServerEntry] {
        &self.lsp_servers
    }

    /// 全局轻提示 Toast 栈。
    pub fn toasts(&self) -> &[Toast] {
        &self.toasts
    }

    /// 多 Agent 协作讨论列表。
    pub fn collab_sessions(&self) -> &[CollabSession] {
        &self.collab_sessions
    }

    /// MCP 工具调用记录。
    pub fn mcp_invocations(&self) -> &[McpInvocationEntry] {
        &self.mcp_invocations
    }

    /// 最近配置热重载时间戳。
    pub fn config_reloaded_at(&self) -> Option<u64> {
        self.config_reloaded_at
    }

    /// 模型组自动故障切换横幅状态。
    pub fn plan_failover(&self) -> Option<&PlanFailoverBanner> {
        self.plan_failover.as_ref()
    }

    /// 已加载插件信息列表。
    pub fn loaded_plugins(&self) -> &[LoadedPluginInfo] {
        &self.loaded_plugins
    }

    /// 当前生效提示词预设状态。
    pub fn prompt(&self) -> Option<&PromptState> {
        self.prompt.as_ref()
    }

    /// 提示词注入守卫累计统计。
    pub fn guard_stats(&self) -> Option<&GuardStatsEvent> {
        self.guard_stats.as_ref()
    }

    /// 生成供 `ChatView` 顶栏/胶囊渲染使用的轻量克隆（按需决定是否克隆整份 `turns`）。
    pub fn clone_chrome(&self, include_turns: bool) -> AgentState {
        let mut current = crate::stores::session_state::SessionState {
            loaded_session_id: self.current.loaded_session_id.clone(),
            started_at: self.current.started_at,
            workspace: self.current.workspace.clone(),
            session_list_synced: self.current.session_list_synced,
            session: self.current.session.clone(),
            permission_mode: self.current.permission_mode.clone(),
            turns: if include_turns {
                self.current.turns.clone()
            } else {
                Vec::new()
            },
            pending_approvals: self.current.pending_approvals.clone(),
            pending_questions: self.current.pending_questions.clone(),
            pending_ask_user: self.current.pending_ask_user.clone(),
            pending_elicitations: self.current.pending_elicitations.clone(),
            pending_plan: self.current.pending_plan.clone(),
            plan: self.current.plan.clone(),
            plan_draft: self.current.plan_draft.clone(),
            plan_steps: self.current.plan_steps.clone(),
            todos: self.current.todos.clone(),
            tokens: self.current.tokens.clone(),
            context_window_size: self.current.context_window_size,
            context_composition: self.current.context_composition.clone(),
            compactions: self.current.compactions.clone(),
            last_error: self.current.last_error.clone(),
            worktree_intent: self.current.worktree_intent.clone(),
            goal_active: self.current.goal_active,
            awaiting_continuation: self.current.awaiting_continuation,
            history_truncated: self.current.history_truncated,
            recoverable_goal: self.current.recoverable_goal.clone(),
            subagents: self.current.subagents.clone(),
            background_tasks: self.current.background_tasks.clone(),
            last_routing: self.current.last_routing.clone(),
            last_stream_error: self.current.last_stream_error.clone(),
            workspace_changes: self.current.workspace_changes.clone(),
            plugin_capabilities: self.current.plugin_capabilities.clone(),
            cache_warming: self.current.cache_warming.clone(),
            stream_recovery: self.current.stream_recovery.clone(),
            task_budget: self.current.task_budget.clone(),
            remote_status_rev: self.current.remote_status_rev,
            remote_host: self.current.remote_host.clone(),
        };
        if !include_turns {
            current.turns.shrink_to_fit();
        }
        AgentState {
            current,
            queued_messages: Vec::new(),
            mcp_servers: Vec::new(),
            lsp_servers: Vec::new(),
            collab_sessions: Vec::new(),
            mcp_invocations: Vec::new(),
            config_reloaded_at: self.config_reloaded_at,
            plan_failover: self.plan_failover.clone(),
            toasts: Vec::new(),
            loaded_plugins: Vec::new(),
            prompt: self.prompt.clone(),
            guard_stats: self.guard_stats.clone(),
        }
    }

    /// 提取当前优先级最高的一条接管交互，供 `TakeoversView` 渲染而无需全量克隆 `turns`。
    pub fn first_pending_takeover(&self) -> Option<PendingTakeover> {
        if let Some(ap) = self.current.pending_approvals.first() {
            return Some(PendingTakeover::Approval(ap.clone()));
        }
        if let Some(q) = self.current.pending_questions.first() {
            return Some(PendingTakeover::Question(q.clone()));
        }
        if let Some(ask) = self.current.pending_ask_user.first() {
            return Some(PendingTakeover::AskUser(ask.clone()));
        }
        if let Some(elicit) = self.current.pending_elicitations.first() {
            return Some(PendingTakeover::Elicitation(elicit.clone()));
        }
        self.current
            .pending_plan
            .as_ref()
            .map(|_| PendingTakeover::Plan)
    }

    /// 生成通知中心抽屉轻量快照（零 `turns` 拷贝）。
    pub fn inbox_snapshot(&self) -> InboxSnapshot {
        InboxSnapshot {
            pending_approvals: self.current.pending_approvals.clone(),
            pending_questions: self.current.pending_questions.clone(),
            pending_ask_user: self.current.pending_ask_user.clone(),
            pending_elicitations: self.current.pending_elicitations.clone(),
            pending_plan: self.current.pending_plan.clone(),
            toasts: self.toasts.clone(),
            has_pending_interaction: self.has_pending_interaction(),
        }
    }
}

#[cfg(test)]
#[cfg_attr(not(feature = "test-support"), allow(dead_code))]
impl AgentState {
    pub(crate) fn set_turns_for_test(&mut self, turns: Vec<Turn>) {
        self.current.turns = turns;
    }

    pub(crate) fn push_turn_for_test(&mut self, turn: Turn) {
        self.current.turns.push(turn);
    }

    pub(crate) fn set_loaded_session_id_for_test(&mut self, id: Option<String>) {
        self.current.loaded_session_id = id;
    }

    pub(crate) fn set_permission_mode_for_test(&mut self, mode: impl Into<String>) {
        self.current.permission_mode = mode.into();
    }

    pub(crate) fn set_tokens_for_test(&mut self, tokens: Option<TokenState>) {
        self.current.tokens = tokens;
    }

    pub(crate) fn set_context_window_size_for_test(&mut self, size: Option<u32>) {
        self.current.context_window_size = size;
    }

    pub(crate) fn set_context_composition_for_test(
        &mut self,
        comp: Option<ContextCompositionState>,
    ) {
        self.current.context_composition = comp;
    }

    pub(crate) fn set_goal_active_for_test(&mut self, active: bool) {
        self.current.goal_active = active;
    }

    pub(crate) fn set_plan_draft_for_test(&mut self, draft: Option<PlanDraftState>) {
        self.current.plan_draft = draft;
    }

    pub(crate) fn push_mcp_server_for_test(&mut self, entry: McpServerEntry) {
        self.mcp_servers.push(entry);
    }

    pub(crate) fn push_pending_approval_for_test(&mut self, item: PendingApproval) {
        self.current.pending_approvals.push(item);
    }

    pub(crate) fn push_pending_question_for_test(&mut self, item: PendingQuestion) {
        self.current.pending_questions.push(item);
    }

    pub(crate) fn set_pending_plan_for_test(&mut self, item: Option<PendingPlan>) {
        self.current.pending_plan = item;
    }

    pub(crate) fn set_subagents_status_for_test(
        &mut self,
        status: Option<Vec<zhuye_protocol::event_msg::SubagentStatusSnapshot>>,
    ) {
        self.current.subagents.last_status = status;
    }

    pub(crate) fn clear_todos_for_test(&mut self) {
        self.current.todos.clear();
    }

    pub(crate) fn push_todo_for_test(&mut self, item: TodoItemState) {
        self.current.todos.push(item);
    }

    pub(crate) fn turns_mut_for_test(&mut self) -> &mut Vec<Turn> {
        &mut self.current.turns
    }

    pub(crate) fn reset_for_test(&mut self, permission_mode: &str) {
        self.current.reset(permission_mode);
    }
}
