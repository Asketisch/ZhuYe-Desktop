//! 后台运行会话缓存与切换投影（直接托管有界 `SessionState`，消除字段镜像漂移与内存无界增长）。

use std::collections::{BTreeMap, HashSet};

use zhuye_protocol::{BackgroundTaskStatusMirror, Event, EventMsg};

use crate::stores::aux_types::is_background_task_active;
use crate::stores::reducer::reduce_event;
use crate::stores::session_state::SessionState;
use crate::stores::turns::mark_turn;
use crate::stores::types::{AgentState, Turn, TurnRunStatus};

/// 前台后台会话托管槽上限（对齐宿主机 `MAX_BACKGROUND_THREADS = 8`）。
const MAX_BACKGROUND_SESSIONS: usize = 8;

/// 后台会话多槽状态中心。
#[derive(Debug, Default)]
pub struct BackgroundSessionsStore {
    by_session: BTreeMap<String, SessionState>,
    lru_order: Vec<String>,
}

impl BackgroundSessionsStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn touch_lru(&mut self, session_id: &str) {
        self.lru_order.retain(|id| id != session_id);
        self.lru_order.push(session_id.to_string());
    }

    fn evict_if_over_cap(&mut self) {
        while self.by_session.len() > MAX_BACKGROUND_SESSIONS {
            // 修复原因/依据：优先回收空闲远程会话与普通空闲会话，避免强制挤掉活跃生成或挂起审批的会话。
            let idle_remote = self.lru_order.iter().position(|id| {
                self.by_session.get(id).is_some_and(|s| {
                    s.remote_host.is_some()
                        && !s.is_session_active()
                        && !s.has_pending_interaction()
                })
            });
            let idle_any = self.lru_order.iter().position(|id| {
                self.by_session
                    .get(id)
                    .is_some_and(|s| !s.is_session_active() && !s.has_pending_interaction())
            });
            let active_no_pending = self.lru_order.iter().position(|id| {
                self.by_session
                    .get(id)
                    .is_some_and(|s| !s.has_pending_interaction())
            });
            let candidate = idle_remote.or(idle_any).or(active_no_pending).unwrap_or(0);
            let evicted_id = self.lru_order.remove(candidate);
            if let Some(evicted) = self.by_session.remove(&evicted_id)
                && (evicted.is_session_active() || evicted.has_pending_interaction())
            {
                tracing::warn!(
                    session_id = %evicted_id,
                    active = evicted.is_session_active(),
                    pending = evicted.has_pending_interaction(),
                    "后台会话缓存已满，被迫驱逐活跃或带挂起交互的会话快照"
                );
            }
        }
    }

    /// 切走前仅当会话仍在运行或存在待决交互时才托管入有界后台表；纯空闲会话已落盘，切回走磁盘重放即可。
    pub(in crate::stores) fn demote(&mut self, session_id: &str, fg: &SessionState) {
        if session_id.is_empty() {
            return;
        }
        if !fg.is_session_active() && !fg.has_pending_interaction() {
            self.clear(session_id);
            return;
        }
        let mut snapshot = fg.clone();
        snapshot.loaded_session_id = Some(session_id.to_string());
        self.by_session.insert(session_id.to_string(), snapshot);
        self.touch_lru(session_id);
        self.evict_if_over_cap();
    }

    /// 消费一条来自后台扇出通道的协议事件（直接复走主 `reduce_event` 并保留完整 `SessionState`）。
    pub fn ingest(&mut self, session_id: &str, event: &Event) {
        if session_id.is_empty() {
            return;
        }
        let mut session = self
            .by_session
            .remove(session_id)
            .unwrap_or_else(|| SessionState {
                loaded_session_id: Some(session_id.to_string()),
                started_at: Some(chrono::Utc::now()),
                ..SessionState::new()
            });
        if session.started_at.is_none() {
            session.started_at = Some(chrono::Utc::now());
        }
        let mut temp_state = AgentState {
            current: session,
            ..AgentState::new()
        };

        let effects = reduce_event(&mut temp_state, event);
        if effects.quota_exhausted.is_some()
            || effects.routing_failover.is_some()
            || effects.error_failover_check.is_some()
        {
            tracing::warn!(
                session_id = %session_id,
                quota = effects.quota_exhausted.is_some(),
                routing = effects.routing_failover.is_some(),
                error_check = effects.error_failover_check.is_some(),
                "后台会话触发模型配额或故障切换信号"
            );
        }

        if matches!(&event.msg, EventMsg::TurnAborted(_)) {
            close_streaming_turns(&mut temp_state.current, TurnRunStatus::Aborted);
        } else if matches!(
            &event.msg,
            EventMsg::TurnComplete(_) | EventMsg::ShutdownComplete
        ) {
            close_streaming_turns(&mut temp_state.current, TurnRunStatus::Done);
            if matches!(&event.msg, EventMsg::ShutdownComplete) {
                mark_active_tasks_killed(&mut temp_state.current);
            }
        }

        if temp_state.current.is_session_active()
            || temp_state.current.has_pending_interaction()
            || !temp_state.current.turns.is_empty()
        {
            self.by_session
                .insert(session_id.to_string(), temp_state.current);
            self.touch_lru(session_id);
            self.evict_if_over_cap();
        } else {
            self.lru_order.retain(|id| id != session_id);
        }
    }

    /// 切回目标会话时，把磁盘 rollout 重放列表与后台内存中更鲜的未落盘/流式回合按双 ID 并集合并。
    pub(in crate::stores) fn merge_pending_into(
        &mut self,
        session_id: &str,
        replayed_turns: Vec<Turn>,
    ) -> (Vec<Turn>, Option<SessionState>) {
        self.lru_order.retain(|id| id != session_id);
        let Some(bg_state) = self.by_session.remove(session_id) else {
            return (replayed_turns, None);
        };
        let merged = merge_turns_preserving_live(replayed_turns, &bg_state.turns);
        (merged, Some(bg_state))
    }

    /// 当后台事件通道滞后（`LagGap`）或宿主机驱逐/清场后，按宿主机存活后台表校准运行态，消除幽灵呼吸灯。
    pub fn reconcile_with_host(&mut self, live_bg_ids: &HashSet<String>) -> bool {
        let mut changed = false;
        for (sid, sess) in &mut self.by_session {
            if sess.is_session_active() && !live_bg_ids.contains(sid) {
                close_streaming_turns(sess, TurnRunStatus::Done);
                mark_active_tasks_killed(sess);
                changed = true;
            }
        }
        changed
    }

    /// 只读迭代当前内存托管的后台会话快照（供侧栏与实时投影读取）。
    pub(in crate::stores) fn iter(&self) -> impl Iterator<Item = (&String, &SessionState)> {
        self.by_session.iter()
    }

    /// 获取指定后台会话的可变引用（用于同步刷新标志位）。
    pub(in crate::stores) fn get_mut(&mut self, session_id: &str) -> Option<&mut SessionState> {
        self.by_session.get_mut(session_id)
    }

    /// 取出并移除指定后台会话快照（供懒建连完成或会话切换时直接接管）。
    pub(in crate::stores) fn take(&mut self, session_id: &str) -> Option<SessionState> {
        self.lru_order.retain(|id| id != session_id);
        self.by_session.remove(session_id)
    }

    /// 清理某会话的后台快照。
    pub fn clear(&mut self, session_id: &str) {
        self.by_session.remove(session_id);
        self.lru_order.retain(|id| id != session_id);
    }

    /// 统计当前可展示的活跃/有内容后台会话数（零 SessionInfo 克隆，供侧栏增量键快速判定）。
    pub(in crate::stores) fn live_session_count(&self, exclude_fg: Option<&str>) -> usize {
        self.by_session
            .iter()
            .filter(|(bg_id, s)| {
                exclude_fg != Some(bg_id.as_str())
                    && !(s.turns.is_empty()
                        && !s.is_session_active()
                        && !s.has_pending_interaction())
                    && zhuye_protocol::ThreadId::parse_str(bg_id).is_ok()
            })
            .count()
    }

    /// 返回当前所有仍在运行的后台会话 ID 列表。
    pub fn running_ids(&self) -> Vec<String> {
        self.by_session
            .iter()
            .filter(|(_, s)| s.is_session_active())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// 查询所有后台会话的未读挂起交互总数（供窗口/Dock 徽标聚合）。
    pub fn total_pending_count(&self) -> usize {
        self.by_session
            .values()
            .map(SessionState::pending_interaction_count)
            .sum()
    }

    /// 返回存在待决交互的后台会话列表：`(session_id, is_plan)`（`pending_plan` 优先）。
    pub fn pending_sessions(&self) -> Vec<(String, bool)> {
        self.by_session
            .iter()
            .filter_map(|(id, s)| {
                if s.pending_plan.is_some() {
                    Some((id.clone(), true))
                } else if s.has_blocking_takeover() {
                    Some((id.clone(), false))
                } else {
                    None
                }
            })
            .collect()
    }
}

pub(in crate::stores) fn merge_turns_preserving_live(
    replayed_turns: Vec<Turn>,
    live_turns: &[Turn],
) -> Vec<Turn> {
    let mut merged = replayed_turns;
    for live_turn in live_turns {
        let match_pos = merged.iter().position(|replayed| {
            replayed.id == live_turn.id
                || replayed.rollout_id.as_deref() == Some(live_turn.id.as_str())
                || live_turn.rollout_id.as_deref().is_some_and(|rid| {
                    replayed.id == rid || replayed.rollout_id.as_deref() == Some(rid)
                })
        });
        if let Some(idx) = match_pos {
            // 修复原因/依据：LagGap 丢包后残缺的 Streaming 直播态不得整轮覆盖磁盘上更完整的回放项，
            // 仅在 live 条目不少于回放时整轮替换；否则保留回放项并沿用 live id（若仍 Streaming 则保留状态）。
            if live_turn.items.len() >= merged[idx].items.len() {
                merged[idx] = live_turn.clone();
            } else {
                merged[idx].id = live_turn.id.clone();
                if live_turn.rollout_id.is_some() {
                    merged[idx].rollout_id = live_turn.rollout_id.clone();
                }
                if live_turn.status == TurnRunStatus::Streaming {
                    merged[idx].status = TurnRunStatus::Streaming;
                }
            }
        } else {
            merged.push(live_turn.clone());
        }
    }
    merged
}

fn close_streaming_turns(sess: &mut SessionState, target_status: TurnRunStatus) {
    let still_streaming: Vec<String> = sess
        .turns
        .iter()
        .filter(|t| t.status == TurnRunStatus::Streaming)
        .map(|t| t.id.clone())
        .collect();
    for tid in still_streaming {
        mark_turn(&mut sess.turns, &tid, target_status, None, None);
    }
}

fn mark_active_tasks_killed(sess: &mut SessionState) {
    for task in &mut sess.background_tasks {
        if is_background_task_active(task.status) {
            task.status = BackgroundTaskStatusMirror::Killed;
        }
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

    #[test]
    fn reconcile_clears_ghost_running_and_shutdown_closes_streaming() {
        let mut store = BackgroundSessionsStore::new();
        store.ingest(
            "sess-evicted",
            &Event::new(
                "sub-1",
                EventMsg::TurnStarted(TurnStartedEvent {
                    turn_id: TurnId::new(),
                    user_message_id: None,
                }),
            ),
        );
        assert_eq!(store.running_ids(), vec!["sess-evicted".to_string()]);
        assert!(store.reconcile_with_host(&HashSet::new()));
        assert!(store.running_ids().is_empty());
    }

    #[test]
    fn demote_skips_idle_sessions_and_caps_background_slots() {
        let mut store = BackgroundSessionsStore::new();
        let idle = SessionState {
            turns: vec![Turn {
                id: "t1".into(),
                rollout_id: None,
                items: Vec::new(),
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            }],
            ..SessionState::new()
        };
        store.demote("idle-1", &idle);
        assert!(
            store.by_session.is_empty(),
            "纯空闲会话不应常驻后台内存缓存"
        );

        for i in 0..(MAX_BACKGROUND_SESSIONS + 3) {
            let mut active = SessionState::new();
            active.turns.push(Turn {
                id: format!("t-{i}"),
                rollout_id: None,
                items: Vec::new(),
                status: TurnRunStatus::Streaming,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            });
            store.demote(&format!("active-{i}"), &active);
        }
        assert_eq!(store.by_session.len(), MAX_BACKGROUND_SESSIONS);
    }

    #[test]
    fn merge_turns_preserving_live_keeps_submission_id_and_streaming_items() {
        let replayed = vec![Turn {
            id: "rollout-turn-1".into(),
            rollout_id: Some("rollout-turn-1".into()),
            items: Vec::new(),
            status: TurnRunStatus::Done,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
        }];
        let live = vec![Turn {
            id: "sub-id-1".into(),
            rollout_id: Some("rollout-turn-1".into()),
            items: vec![crate::stores::types::TurnItem::UserText {
                text: "streaming delta".into(),
            }],
            status: TurnRunStatus::Streaming,
            tokens: None,
            duration_ms: None,
            completed_at: None,
            complete_status: None,
        }];
        let merged = merge_turns_preserving_live(replayed, &live);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].id, "sub-id-1");
        assert_eq!(merged[0].status, TurnRunStatus::Streaming);
        assert_eq!(merged[0].items.len(), 1);
    }
}
