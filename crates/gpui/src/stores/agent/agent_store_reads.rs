//! `AgentStore` 只读投影与查询接口（与写变更/异步副作用隔离）。

use std::collections::HashMap;

use zhuye_desktop_host::domain::session_title::clean_message_text_for_title;
use zhuye_protocol::{SessionInfo, ThreadId, derive_title};

use crate::stores::agent_store::AgentStore;
use crate::stores::session_state::SessionState;
use crate::stores::state_accessors::{InboxSnapshot, PendingTakeover};
use crate::stores::types::{AgentState, TurnItem};

fn derive_live_session_title(sess: &SessionState) -> Option<String> {
    let user_title = sess.turns.iter().find_map(|turn| {
        turn.items.iter().find_map(|item| match item {
            TurnItem::UserText { text } => {
                clean_message_text_for_title(text, false).and_then(|c| derive_title(&c))
            }
            _ => None,
        })
    });
    if user_title.is_some() {
        return user_title;
    }
    sess.turns.iter().find_map(|turn| {
        turn.items.iter().find_map(|item| match item {
            TurnItem::AssistantText { text, .. } => {
                clean_message_text_for_title(text, true).and_then(|c| derive_title(&c))
            }
            _ => None,
        })
    })
}

fn session_state_to_live_info(
    session_id: &str,
    sess: &SessionState,
    fallback_workspace: Option<&str>,
) -> Option<SessionInfo> {
    let tid = ThreadId::parse_str(session_id).ok()?;
    if sess.turns.is_empty() && !sess.is_session_active() && !sess.has_pending_interaction() {
        return None;
    }
    let workspace = match sess.workspace.as_deref() {
        Some("") => None,
        Some(ws) => Some(ws.trim().to_string()).filter(|w| !w.is_empty()),
        None => fallback_workspace
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(str::to_string),
    };
    let (input_tokens, output_tokens, total_tokens, cost_usd) =
        sess.tokens
            .as_ref()
            .map_or((0_u64, 0_u64, 0_u64, None), |t| {
                (
                    u64::from(t.turn.input),
                    u64::from(t.turn.output),
                    t.session_total.max(u64::from(t.turn.total)),
                    (t.session_cost > 0.0)
                        .then_some(t.session_cost)
                        .or(t.turn.cost_usd),
                )
            });
    Some(SessionInfo {
        session_id: tid,
        model: sess
            .session
            .as_ref()
            .map(|s| s.model.clone())
            .unwrap_or_default(),
        started_at: sess.started_at.unwrap_or_else(chrono::Utc::now),
        message_count: sess.turns.len().max(1),
        title: derive_live_session_title(sess),
        input_tokens,
        output_tokens,
        total_tokens,
        cost_usd,
        workspace,
        parent_session_id: None,
    })
}

impl AgentStore {
    /// 只读访问当前聚合状态（写操作与副作用一律经语义动作方法完成）。
    pub fn state(&self) -> &AgentState {
        &self.state
    }

    /// 只读获取当前目标模式（Goal）运行快照。
    pub fn goal_snapshot(&self) -> Option<&zhuye_protocol::GoalState> {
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

    /// 统计当前内存托管的前台与后台活跃会话数（零分配，供侧栏增量键快速判定）。
    pub fn live_session_count(&self) -> usize {
        let mut count = 0usize;
        let fg_id = self.state.current.loaded_session_id.as_deref();
        if let Some(id) = fg_id
            && !(self.state.current.turns.is_empty()
                && !self.state.current.is_session_active()
                && !self.state.current.has_pending_interaction())
            && ThreadId::parse_str(id).is_ok()
        {
            count += 1;
        }
        count + self.background.live_session_count(fg_id)
    }

    /// 生成当前内存托管的前台与后台活跃会话只读列表，供侧栏在磁盘落盘竞态窗口或离线刷新前兜底展示。
    pub fn live_session_snapshots(&self, fallback_workspace: Option<&str>) -> Vec<SessionInfo> {
        let mut out = Vec::new();
        if let Some(fg_id) = self.state.current.loaded_session_id.as_deref()
            && let Some(info) =
                session_state_to_live_info(fg_id, &self.state.current, fallback_workspace)
        {
            out.push(info);
        }
        for (bg_id, bg_state) in self.background.iter() {
            if self.state.current.loaded_session_id.as_deref() == Some(bg_id.as_str()) {
                continue;
            }
            if let Some(info) = session_state_to_live_info(bg_id, bg_state, None) {
                out.push(info);
            }
        }
        out
    }

    /// 汇总前后台内存会话对应的远程 SSH 主机映射 `session_id -> host_name`。
    pub fn remote_host_by_session(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Some(fg_id) = self.state.current.loaded_session_id.as_deref()
            && let Some(host) = self.state.current.remote_host.as_deref()
        {
            map.insert(fg_id.to_string(), host.to_string());
        }
        for (bg_id, bg_state) in self.background.iter() {
            if let Some(host) = bg_state.remote_host.as_deref() {
                map.entry(bg_id.clone()).or_insert_with(|| host.to_string());
            }
        }
        map
    }

    /// 仅限测试注入 Goal 运行快照，避免对外暴露可变字段。
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn set_goal_snapshot_for_test(
        &mut self,
        snapshot: Option<zhuye_protocol::GoalState>,
    ) {
        self.goal_snapshot = snapshot;
    }
}
