//! 后台运行会话缓存与切换投影（对齐 `src/stores/backgroundSessions.ts`）。

use std::collections::BTreeMap;

use zhuye_protocol::{Event, EventMsg};

use crate::stores::aux_types::{BackgroundTaskMirror, is_background_task_active};
use crate::stores::reducer::reduce_event;
use crate::stores::turns::mark_turn;
use crate::stores::types::{
    AgentState, PendingApproval, PendingAskUser, PendingElicitation, PendingPlan, PendingQuestion,
    TodoItemState, Turn, TurnRunStatus, now_ms,
};

/// 单个切走后的后台会话轻量投影快照。
#[derive(Debug, Clone, Default)]
pub struct BackgroundScratch {
    pub turns: Vec<Turn>,
    pub pending_approvals: Vec<PendingApproval>,
    pub pending_questions: Vec<PendingQuestion>,
    pub pending_ask_user: Vec<PendingAskUser>,
    pub pending_elicitations: Vec<PendingElicitation>,
    pub pending_plan: Option<PendingPlan>,
    pub todos: Vec<TodoItemState>,
    pub permission_mode: String,
    pub background_tasks: Vec<BackgroundTaskMirror>,
}

impl BackgroundScratch {
    /// 构建可复用主 `reduce_event` 的轻量 [`AgentState`]。
    fn into_agent_state(self) -> AgentState {
        AgentState {
            turns: self.turns,
            pending_approvals: self.pending_approvals,
            pending_questions: self.pending_questions,
            pending_ask_user: self.pending_ask_user,
            pending_elicitations: self.pending_elicitations,
            pending_plan: self.pending_plan,
            todos: self.todos,
            permission_mode: self.permission_mode,
            background_tasks: self.background_tasks,
            ..AgentState::new()
        }
    }

    fn from_agent_state(s: AgentState) -> Self {
        Self {
            turns: s.turns,
            pending_approvals: s.pending_approvals,
            pending_questions: s.pending_questions,
            pending_ask_user: s.pending_ask_user,
            pending_elicitations: s.pending_elicitations,
            pending_plan: s.pending_plan,
            todos: s.todos,
            permission_mode: s.permission_mode,
            background_tasks: s.background_tasks,
        }
    }

    /// 统计当前待用户裁决的挂起交互总数。
    pub fn pending_count(&self) -> usize {
        self.pending_approvals.len()
            + self.pending_questions.len()
            + self.pending_ask_user.len()
            + self.pending_elicitations.len()
            + usize::from(self.pending_plan.is_some())
    }

    /// 判断是否仍有流式进行中的回合或活跃后台进程。
    pub fn is_running(&self) -> bool {
        self.turns
            .iter()
            .any(|t| t.status == TurnRunStatus::Streaming)
            || self
                .background_tasks
                .iter()
                .any(|t| is_background_task_active(t.status))
    }
}

/// 后台会话多槽状态中心。
#[derive(Debug, Default)]
pub struct BackgroundSessionsStore {
    by_session: BTreeMap<String, BackgroundScratch>,
    running_since: BTreeMap<String, u64>,
}

impl BackgroundSessionsStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切走前将前台正在跑/有活跃后台进程/有挂起交互/已有缓存的会话降级托管到后台槽。
    pub fn demote(&mut self, session_id: &str, fg: &AgentState) {
        if session_id.is_empty() {
            return;
        }
        let has_streaming = fg
            .turns
            .iter()
            .any(|t| t.status == TurnRunStatus::Streaming);
        let has_active_bg = fg
            .background_tasks
            .iter()
            .any(|t| is_background_task_active(t.status));
        let has_pending = !fg.pending_approvals.is_empty()
            || !fg.pending_questions.is_empty()
            || !fg.pending_ask_user.is_empty()
            || !fg.pending_elicitations.is_empty()
            || fg.pending_plan.is_some();

        if !has_streaming && !has_active_bg && !has_pending && fg.turns.is_empty() {
            return;
        }
        let scratch = BackgroundScratch {
            turns: fg.turns.clone(),
            pending_approvals: fg.pending_approvals.clone(),
            pending_questions: fg.pending_questions.clone(),
            pending_ask_user: fg.pending_ask_user.clone(),
            pending_elicitations: fg.pending_elicitations.clone(),
            pending_plan: fg.pending_plan.clone(),
            todos: fg.todos.clone(),
            permission_mode: fg.permission_mode.clone(),
            background_tasks: fg.background_tasks.clone(),
        };
        if has_streaming || has_active_bg {
            self.running_since
                .entry(session_id.to_string())
                .or_insert_with(now_ms);
        }
        self.by_session.insert(session_id.to_string(), scratch);
    }

    /// 消费一条来自后台扇出通道的协议事件（直接复走主 `reduce_event`）。
    pub fn ingest(&mut self, session_id: &str, event: &Event) {
        if session_id.is_empty() {
            return;
        }
        let mut temp_state = self
            .by_session
            .remove(session_id)
            .map(BackgroundScratch::into_agent_state)
            .unwrap_or_default();

        let _ = reduce_event(&mut temp_state, event);

        match &event.msg {
            EventMsg::TurnStarted(_)
            | EventMsg::AgentMessageDelta(_)
            | EventMsg::ThinkingDelta(_)
            | EventMsg::ToolCallBegin(_) => {
                self.running_since
                    .entry(session_id.to_string())
                    .or_insert_with(now_ms);
            }
            EventMsg::BackgroundTaskUpdated(bg) => {
                let has_streaming = temp_state
                    .turns
                    .iter()
                    .any(|t| t.status == TurnRunStatus::Streaming);
                let has_active_bg = temp_state
                    .background_tasks
                    .iter()
                    .any(|t| is_background_task_active(t.status));
                if is_background_task_active(bg.status) {
                    self.running_since
                        .entry(session_id.to_string())
                        .or_insert_with(now_ms);
                } else if !has_streaming && !has_active_bg {
                    self.running_since.remove(session_id);
                }
            }
            EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_) | EventMsg::ShutdownComplete => {
                // 兜底把未明确关闭的流式 Turn 闭合；若仍有后台进程运行则保留 running_since。
                let still_streaming: Vec<String> = temp_state
                    .turns
                    .iter()
                    .filter(|t| t.status == TurnRunStatus::Streaming)
                    .map(|t| t.id.clone())
                    .collect();
                for tid in still_streaming {
                    mark_turn(&mut temp_state.turns, &tid, TurnRunStatus::Done, None, None);
                }
                if !temp_state
                    .background_tasks
                    .iter()
                    .any(|t| is_background_task_active(t.status))
                {
                    self.running_since.remove(session_id);
                }
            }
            _ => {}
        }

        let scratch = BackgroundScratch::from_agent_state(temp_state);
        self.by_session.insert(session_id.to_string(), scratch);
    }

    /// 切回目标会话时，把磁盘 rollout 重放列表与后台内存中更鲜的未落盘/流式回合按双 ID 并集合并。
    pub fn merge_pending_into(
        &mut self,
        session_id: &str,
        replayed_turns: Vec<Turn>,
    ) -> (Vec<Turn>, Option<BackgroundScratch>) {
        self.running_since.remove(session_id);
        let Some(scratch) = self.by_session.remove(session_id) else {
            return (replayed_turns, None);
        };

        let mut merged = replayed_turns;
        for live_turn in &scratch.turns {
            let match_pos = merged.iter().position(|replayed| {
                replayed.id == live_turn.id
                    || replayed.rollout_id.as_deref() == Some(live_turn.id.as_str())
                    || live_turn.rollout_id.as_deref().is_some_and(|rid| {
                        replayed.id == rid || replayed.rollout_id.as_deref() == Some(rid)
                    })
            });
            if let Some(idx) = match_pos {
                // 保留直播态 Turn ID（`Submission.id`），确保切回后到来的 delta 继续命中该 Turn。
                if live_turn.status == TurnRunStatus::Streaming
                    || live_turn.items.len() >= merged[idx].items.len()
                {
                    merged[idx] = live_turn.clone();
                } else {
                    merged[idx].id = live_turn.id.clone();
                    if live_turn.rollout_id.is_some() {
                        merged[idx].rollout_id = live_turn.rollout_id.clone();
                    }
                }
            } else {
                merged.push(live_turn.clone());
            }
        }

        (merged, Some(scratch))
    }

    /// 清理某会话的后台快照。
    pub fn clear(&mut self, session_id: &str) {
        self.by_session.remove(session_id);
        self.running_since.remove(session_id);
    }

    /// 返回当前所有仍在运行的后台会话 ID 列表。
    pub fn running_ids(&self) -> Vec<String> {
        self.by_session
            .iter()
            .filter(|(_, s)| s.is_running())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// 查询所有后台会话的未读挂起交互总数（供窗口/Dock 徽标聚合）。
    pub fn total_pending_count(&self) -> usize {
        self.by_session
            .values()
            .map(BackgroundScratch::pending_count)
            .sum()
    }

    /// 查询特定会话的待确认数。
    pub fn pending_count(&self, session_id: &str) -> usize {
        self.by_session
            .get(session_id)
            .map_or(0, BackgroundScratch::pending_count)
    }

    /// 查询后台运行时长起始时间戳。
    pub fn running_since(&self, session_id: &str) -> Option<u64> {
        self.running_since.get(session_id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::TurnId;
    use zhuye_protocol::event_msg::{AgentMessageDelta, TurnStartedEvent};

    #[test]
    fn merge_pending_preserves_live_submission_id_across_rollout_match() {
        let mut store = BackgroundSessionsStore::new();
        let tid = TurnId::new();
        let tid_str = tid.to_string();

        // 后台流式启动携带 Submission.id = "sub-42" 与 rollout TurnId = tid
        store.ingest(
            "sess-1",
            &Event::new(
                "sub-42",
                EventMsg::TurnStarted(TurnStartedEvent {
                    turn_id: tid,
                    user_message_id: None,
                }),
            ),
        );
        store.ingest(
            "sess-1",
            &Event::new(
                "sub-42",
                EventMsg::AgentMessageDelta(AgentMessageDelta {
                    delta: "streaming tail".into(),
                }),
            ),
        );

        let replayed = vec![Turn {
            id: tid_str.clone(),
            rollout_id: Some(tid_str.clone()),
            items: Vec::new(),
            status: TurnRunStatus::Done,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
        }];

        let (merged, _) = store.merge_pending_into("sess-1", replayed);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "sub-42");
        assert_eq!(merged[0].rollout_id.as_deref(), Some(tid_str.as_str()));
        assert_eq!(merged[0].status, TurnRunStatus::Streaming);
    }
}
