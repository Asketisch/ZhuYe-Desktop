//! 新会话 id 分配与会话重绑恢复服务。

use zhuye_protocol::{
    PendingInteraction, PermissionMode, PromptSelection, RolloutRecord, ThreadId,
};

use crate::error::{HostError, HostResult};
use crate::services::agent::permission_mode_str;
use crate::session_replay::{replay_session, sessions_base};
use crate::state::MinimalAgent;

/// `bind_session` 的返回结构。
#[derive(Debug, Clone, serde::Serialize)]
pub struct BindSessionOutput {
    /// 绑定后线程的当前 PermissionMode（线格式字符串，如 `"plan"`）。
    pub permission_mode: String,
    /// 该会话当前的挂起人机交互快照（审批 / 问答 / 询问 / plan，按注册时刻升序）。
    #[serde(default)]
    pub pending_gates: Vec<PendingInteraction>,
    /// 该会话的提示词选择 override（`None` = 跟随全局默认）。
    #[serde(default)]
    pub prompt_selection: Option<PromptSelection>,
}

/// 预分配一个新 session id（路由用，不在此落盘，避免空 JSONL）。
pub fn create_session() -> String {
    ThreadId::new().to_string()
}

/// 把后端 `AgentThread` 绑到指定 session id（远程直通 / 本地回放 → preload → 重建）。
pub async fn bind_session(agent: &MinimalAgent, id: ThreadId) -> HostResult<BindSessionOutput> {
    if crate::state::remote::is_remote_session(agent, &id.to_string()).await {
        crate::state::remote::set_foreground_remote(agent, Some(id.to_string()));
        return Ok(BindSessionOutput {
            permission_mode: id.to_string(),
            pending_gates: Vec::new(),
            prompt_selection: None,
        });
    }
    crate::state::remote::set_foreground_remote(agent, None);

    let _config_write = agent.inner.config_write_lock.lock().await;
    let _transition = agent.inner.session_transition_lock.lock().await;
    if !agent.model_registry_ready() {
        return Err(HostError {
            msg: "agent not installed yet".into(),
        });
    }
    let base = sessions_base().ok_or_else(|| HostError {
        msg: "no home dir".into(),
    })?;
    let records = replay_session(&base, &id).await.map_err(|e| HostError {
        msg: format!("replay_session({id}) failed: {e:#}"),
    })?;
    if let Some(workspace) = records.iter().find_map(|record| match record {
        RolloutRecord::SessionMeta { workspace, .. } => workspace.as_deref(),
        _ => None,
    }) && !crate::workspace_state::same_path(std::path::Path::new(workspace), &agent.workspace())
    {
        return Err(HostError {
            msg: format!(
                "session belongs to workspace {workspace}; select that workspace before opening it"
            ),
        });
    }
    let preload = zhuye_core::resume::records_to_preload(&records);
    let initial_mode = records.iter().rev().find_map(|r| match r {
        RolloutRecord::PermissionModeChanged { to, .. } => Some(match to {
            PermissionMode::Bypass => PermissionMode::Prompt,
            other => *other,
        }),
        _ => None,
    });
    let unsettled = zhuye_core::resume::unsettled_tool_executions(&records);
    crate::state::rebind::rebind_session_with_recovery(agent, id, preload, initial_mode, unsettled)
        .map_err(|e| HostError {
            msg: format!("rebind_session failed: {e:#}"),
        })?;

    let mode = agent.inner.thread.lock().as_ref().map_or_else(
        || "auto".to_string(),
        |t| permission_mode_str(t.config().permission_mode()).to_string(),
    );
    let pending_gates = agent.filter_resolved_plan_gates(
        agent
            .inner
            .thread
            .lock()
            .as_ref()
            .map(|t| t.pending_interactions())
            .unwrap_or_default(),
    );
    Ok(BindSessionOutput {
        permission_mode: mode,
        pending_gates,
        prompt_selection: records
            .iter()
            .rev()
            .find_map(|r| match r {
                RolloutRecord::PromptSelectionChanged { selection } => Some(selection.clone()),
                _ => None,
            })
            .flatten(),
    })
}
