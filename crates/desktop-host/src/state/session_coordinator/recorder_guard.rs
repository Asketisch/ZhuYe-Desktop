//! 协调同一会话的 rollout 写入，确保删除和归档后前台/后台线程与延迟写入不再落盘。

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use tokio::sync::RwLock;
use zhuye_protocol::{
    PermissionMode, RolloutError, RolloutRecord, RolloutRecorder, SessionInfo, ThreadId, TurnId,
};

use super::SessionCoordinator;
use super::background::remove_background_for_deactivate;
use crate::state::MinimalAgent;

/// 单会话 rollout 写入排他闸门。
#[derive(Debug)]
pub struct RecorderGate {
    enabled: RwLock<bool>,
}

impl RecorderGate {
    fn new() -> Self {
        Self {
            enabled: RwLock::new(true),
        }
    }

    async fn deactivate(&self) {
        *self.enabled.write().await = false;
    }

    /// 持有读锁直到该会话的文件操作完成，删除或归档会等待它退出。
    pub async fn acquire(&self) -> anyhow::Result<tokio::sync::RwLockReadGuard<'_, bool>> {
        let enabled = self.enabled.read().await;
        if !*enabled {
            anyhow::bail!("session recorder is closed");
        }
        Ok(enabled)
    }
}

pub(super) fn gate_for(coord: &SessionCoordinator, id: ThreadId) -> Arc<RecorderGate> {
    let mut gates = coord.recorder_gates.lock();
    gates.retain(|_, gate| gate.strong_count() > 0);
    if let Some(gate) = gates.get(&id).and_then(Weak::upgrade) {
        return gate;
    }
    let gate = Arc::new(RecorderGate::new());
    gates.insert(id, Arc::downgrade(&gate));
    gate
}

/// 停用指定会话：若在前台则取消并解除绑定；若仍在后台表则同步取消移除并通知退场；最后关闭写入闸门。
///
/// 调用方必须持有会话过渡锁，直到删除或归档完成。
pub(super) async fn deactivate_session(
    coord: &SessionCoordinator,
    agent: &MinimalAgent,
    id: ThreadId,
) -> Option<PermissionMode> {
    let mode = if coord.bound_session_id() == Some(id) {
        let mode = coord.current_permission_mode();
        if let Some(thread) = coord.current_thread()
            && !thread.cancel_token().is_cancelled()
        {
            thread.cancel_token().cancel();
        }
        *coord.bound_session_id.lock() = None;
        crate::state::exec_tools::unwire_goal_queue(agent);
        if let Some(mut driver) = agent.inner.cron_driver.lock().take() {
            driver.stop();
        }
        if let Some(scheduler) = agent.inner.cron_scheduler.write().as_mut() {
            scheduler.rebind_sender(None);
        }
        mode
    } else {
        None
    };

    // 前台与后台表均彻底清理：修复已切走入后台的会话被删除/归档时线程继续泄漏运行的缺口。
    remove_background_for_deactivate(coord, id);
    agent.finish_plugin_mount_for_session(id).await;

    let gate = coord
        .recorder_gates
        .lock()
        .remove(&id)
        .and_then(|gate| gate.upgrade());
    if let Some(gate) = gate {
        gate.deactivate().await;
    }
    mode
}

/// 受 [`RecorderGate`] 保护的 `RolloutRecorder` 包装。
#[derive(Debug)]
pub struct GuardedRecorder {
    inner: Arc<dyn RolloutRecorder>,
    gate: Arc<RecorderGate>,
}

impl GuardedRecorder {
    pub fn new(inner: impl RolloutRecorder + 'static, gate: Arc<RecorderGate>) -> Self {
        Self {
            inner: Arc::new(inner),
            gate,
        }
    }
}

#[async_trait]
impl RolloutRecorder for GuardedRecorder {
    fn supports_strict_tool_journal(&self) -> bool {
        self.inner.supports_strict_tool_journal()
    }

    async fn record(&self, record: RolloutRecord) -> Result<(), RolloutError> {
        let enabled = self.gate.enabled.read().await;
        if !*enabled {
            return Err(RolloutError::Io(std::io::Error::other(
                "session recorder is closed",
            )));
        }
        let result = self.inner.record(record).await;
        drop(enabled);
        result
    }

    async fn replay(&self, id: ThreadId) -> Result<Vec<RolloutRecord>, RolloutError> {
        self.inner.replay(id).await
    }

    async fn list_sessions(&self) -> Result<Vec<SessionInfo>, RolloutError> {
        self.inner.list_sessions().await
    }

    async fn truncate_after(&self, id: Option<&TurnId>) -> Result<usize, RolloutError> {
        let enabled = self.gate.enabled.read().await;
        if !*enabled {
            return Err(RolloutError::Io(std::io::Error::other(
                "session recorder is closed",
            )));
        }
        let result = self.inner.truncate_after(id).await;
        drop(enabled);
        result
    }

    async fn save_pending_interaction(
        &self,
        interaction: &zhuye_protocol::PendingInteraction,
        turn_id: Option<TurnId>,
    ) -> Result<(), RolloutError> {
        let enabled = self.gate.enabled.read().await;
        if !*enabled {
            return Err(RolloutError::Io(std::io::Error::other(
                "session recorder is closed",
            )));
        }
        let result = self
            .inner
            .save_pending_interaction(interaction, turn_id)
            .await;
        drop(enabled);
        result
    }

    async fn mark_interaction_resolved(
        &self,
        request_id: &str,
        outcome: zhuye_protocol::InteractionOutcome,
    ) -> Result<(), RolloutError> {
        let enabled = self.gate.enabled.read().await;
        if !*enabled {
            return Err(RolloutError::Io(std::io::Error::other(
                "session recorder is closed",
            )));
        }
        let result = self
            .inner
            .mark_interaction_resolved(request_id, outcome)
            .await;
        drop(enabled);
        result
    }

    async fn load_pending_interactions(
        &self,
        session_id: ThreadId,
    ) -> Result<Vec<zhuye_protocol::PendingInteraction>, RolloutError> {
        self.inner.load_pending_interactions(session_id).await
    }
}
