//! `AgentStore` 只读投影与查询接口（与写变更/异步副作用隔离）。

use crate::stores::agent_store::AgentStore;
use crate::stores::state_accessors::{InboxSnapshot, PendingTakeover};
use crate::stores::types::AgentState;

impl AgentStore {
    /// 只读访问当前聚合状态（写操作与副作用一律经语义动作方法完成）。
    pub fn state(&self) -> &AgentState {
        &self.state
    }

    /// 只读获取当前目标模式（Goal）运行快照。
    pub fn goal_snapshot(&self) -> Option<&zhuye_goal::GoalState> {
        self.goal_snapshot.as_ref()
    }

    /// 返回所有正在执行 Turn 或活跃后台进程的后台会话 ID。
    pub fn background_running_ids(&self) -> Vec<String> {
        self.background.running_ids()
    }

    /// 返回带未决交互的后台会话列表 `(session_id, is_plan_approval)`。
    pub fn background_pending_sessions(&self) -> Vec<(String, bool)> {
        self.background.pending_sessions()
    }

    /// 统计前台与全部后台会话当前挂起的待决交互总数（供 Dock 徽标与侧栏使用）。
    pub fn total_pending_interaction_count(&self) -> usize {
        self.state.pending_interaction_count() + self.background.total_pending_count()
    }

    /// 生成仅含顶栏与胶囊所需状态的前台只读快照。
    pub fn clone_chrome(&self, include_turns: bool) -> AgentState {
        self.state.clone_chrome(include_turns)
    }

    /// 提取当前最高优先级接管交互条目（零 `turns` 克隆）。
    pub fn first_pending_takeover(&self) -> Option<PendingTakeover> {
        self.state.first_pending_takeover()
    }

    /// 生成通知中心抽屉轻量只读快照（零 `turns` 克隆）。
    pub fn inbox_snapshot(&self) -> InboxSnapshot {
        self.state.inbox_snapshot()
    }

    /// 仅限测试注入 Goal 运行快照，避免对外暴露可变字段。
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn set_goal_snapshot_for_test(&mut self, snapshot: Option<zhuye_goal::GoalState>) {
        self.goal_snapshot = snapshot;
    }
}
