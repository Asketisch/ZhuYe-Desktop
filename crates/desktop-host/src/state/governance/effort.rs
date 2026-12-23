//! 每会话思考强度（effort）固定槽与未建绑占位存取（与 `governance/permissions.rs` 对称）。

use zhuye_protocol::{ReasoningEffortMirror, ThreadId};

use crate::state::MinimalAgent;

impl MinimalAgent {
    /// 固定指定会话（或未建绑占位）的思考强度，并同步更新匹配当前绑定的存活 `AgentThread`。
    pub fn set_pinned_effort(&self, sid: Option<ThreadId>, effort: ReasoningEffortMirror) {
        const PINNED_EFFORTS_CAP: usize = 1024;
        match sid {
            Some(id) => {
                let mut map = self.inner.pinned_efforts.lock();
                if map.len() >= PINNED_EFFORTS_CAP && !map.contains_key(&id) {
                    map.clear();
                }
                map.insert(id, effort);
                drop(map);
                *self.inner.pending_unbound_effort.lock() = None;
                if self.bound_session_id() == Some(id)
                    && let Some(thread) = self.current_thread()
                {
                    thread.config().set_effort(effort);
                }
            }
            None => {
                *self.inner.pending_unbound_effort.lock() = Some(effort);
                if self.bound_session_id().is_none()
                    && let Some(thread) = self.current_thread()
                {
                    thread.config().set_effort(effort);
                }
            }
        }
    }

    /// 清除未建绑思考强度占位（仅测试或显式复位使用）。
    #[cfg(test)]
    pub fn clear_pending_unbound_effort(&self) {
        *self.inner.pending_unbound_effort.lock() = None;
    }

    /// 查询指定会话（`None` 时查未建绑占位）的固定思考强度，供 `thread_factory` 构造/重绑线程恢复。
    pub fn effective_pinned_effort(&self, sid: Option<ThreadId>) -> Option<ReasoningEffortMirror> {
        match sid {
            Some(id) => self.inner.pinned_efforts.lock().get(&id).copied(),
            None => *self.inner.pending_unbound_effort.lock(),
        }
    }
}
