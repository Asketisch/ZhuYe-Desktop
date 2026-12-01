//! 会话名称写入与会话生命周期操作协调。

use std::path::Path;

use zhuye_protocol::ThreadId;
use zhuye_rollout::index as rollout_index;

use crate::error::{HostError, HostResult};
use crate::session_replay::sessions_base;
use crate::state::MinimalAgent;

/// 使用默认 sessions 根目录重命名会话。
pub async fn rename(agent: &MinimalAgent, id: ThreadId, new_name: &str) -> HostResult<()> {
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    rename_in(agent, &base, id, new_name).await
}

pub(super) async fn rename_in(
    agent: &MinimalAgent,
    base: &Path,
    id: ThreadId,
    name: &str,
) -> HostResult<()> {
    let _transition = agent.inner.session_transition_lock.lock().await;
    super::sidecar::reject_links(&base.join("_names").join(format!("{id}.name")))?;
    std::fs::create_dir_all(base.join("_names")).map_err(HostError::from)?;
    rollout_index::rename_session(base, id, name).map_err(HostError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rename_waits_for_session_lifecycle_operation() {
        let agent = MinimalAgent::new_empty();
        let dir = tempfile::tempdir().unwrap();
        let id = ThreadId::new();
        let transition = agent.inner.session_transition_lock.lock().await;
        let task = {
            let agent = agent.clone();
            let base = dir.path().to_path_buf();
            tokio::spawn(async move { rename_in(&agent, &base, id, "name").await })
        };
        tokio::task::yield_now().await;
        assert!(!task.is_finished());
        assert!(!dir.path().join("_names").exists());
        drop(transition);
        task.await.unwrap().unwrap();
        assert_eq!(
            rollout_index::read_session_name(dir.path(), id)
                .unwrap()
                .as_deref(),
            Some("name")
        );
    }
}
