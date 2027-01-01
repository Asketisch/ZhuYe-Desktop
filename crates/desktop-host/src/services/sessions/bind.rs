//! 新会话 id 分配与会话重绑恢复服务。

use zhuye_protocol::{
    PendingInteraction, PermissionMode, PromptSelection, RolloutRecord, ThreadId,
};

use crate::error::{HostError, HostResult};
use crate::services::agent::permission_mode_str;
use crate::session_replay::{replay_session, sessions_base};
use crate::state::MinimalAgent;

/// `bind_session` 的返回结构。
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct BindSessionOutput {
    /// 绑定后线程的当前 PermissionMode（线格式字符串，如 `"plan"`）。
    pub permission_mode: String,
    /// 该会话当前的挂起人机交互快照（审批 / 问答 / 询问 / plan，按注册时刻升序）。
    #[serde(default)]
    pub pending_gates: Vec<PendingInteraction>,
    /// 该会话的提示词选择 override（`None` = 跟随全局默认）。
    #[serde(default)]
    pub prompt_selection: Option<PromptSelection>,
    /// 该会话可恢复的未完成/被中断目标快照（无或已终结时为 `None`）。
    #[serde(default)]
    pub recoverable_goal: Option<super::PersistedGoalRecord>,
    /// 对端远端会话在快照时刻是否正在运行（仅远程附着会话有效）。
    #[serde(default)]
    pub live_running: bool,
    /// 对端远端会话当前在途流缓冲预览 JSON（供中途接入立即可见）。
    #[serde(default)]
    pub in_flight_preview: Option<serde_json::Value>,
}

/// 预分配一个新 session id（路由用，不在此落盘，避免空 JSONL）。
pub fn create_session() -> String {
    ThreadId::new().to_string()
}

/// 把后端 `AgentThread` 绑到指定 session id，并同步返回已从磁盘回放的 `RolloutRecord`（避免调用方二次全文件读盘）。
pub async fn bind_session_with_records(
    agent: &MinimalAgent,
    id: ThreadId,
) -> HostResult<(BindSessionOutput, Vec<RolloutRecord>)> {
    let sid_str = id.to_string();
    let mut is_remote = crate::state::remote::is_remote_session(agent, &sid_str).await;
    if !is_remote
        && let Some((host_key, cwd)) = agent.remote_session_workspace(&sid_str)
        && crate::state::parse_tailscale_peer_key(&host_key).is_some()
    {
        // 修复原因/依据：侧栏发现的对端实时/历史会话在用户点击前尚未建立 WS 附着，
        // 若不在此自动 attach，则会误走本地磁盘回放并报会话不存在。
        let ep = crate::services::connect::resolve_tailscale_endpoint(agent, &host_key)
            .await
            .ok_or_else(|| HostError {
                msg: format!("Tailscale 节点端点未找到或已离线: {host_key}"),
            })?;
        crate::services::connect::tailscale_resume_session(
            agent,
            &ep,
            &cwd,
            Some(&sid_str),
            false,
            None,
        )
        .await?;
        is_remote = true;
    }
    if is_remote {
        if agent.bound_session_id().is_some() {
            let _transition = agent.lock_session_transition().await;
            agent
                .sessions()
                .unbind_foreground(agent, false)
                .map_err(|e| HostError {
                    msg: format!("unbind_foreground failed: {e:#}"),
                })?;
        }
        crate::state::remote::bind_foreground_remote(agent, &sid_str).await;
        let mut mode = agent.sessions().current_permission_mode().map_or_else(
            || "auto".to_string(),
            |m| permission_mode_str(m).to_string(),
        );
        let mut pending_gates = Vec::new();
        let mut live_running = false;
        let mut in_flight_preview = None;
        let mut records_opt = None;

        if let Some((host_key, cwd)) = agent
            .foreground_remote_workspace()
            .or_else(|| agent.remote_session_workspace(&sid_str))
            && crate::state::parse_tailscale_peer_key(&host_key).is_some()
            && let Some(ep) =
                crate::services::connect::resolve_tailscale_endpoint(agent, &host_key).await
            && let Ok(snap) = crate::services::connect::fetch_tailscale_peer_snapshot(
                agent,
                &ep,
                &sid_str,
                Some(&cwd),
            )
            .await
        {
            live_running = snap
                .get("running")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Some(m) = snap
                .get("permission_mode")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                mode = m.to_string();
            }
            if let Some(p) = snap.get("pending_interactions").cloned()
                && let Ok(parsed) = serde_json::from_value::<Vec<PendingInteraction>>(p)
            {
                pending_gates = parsed;
            }
            in_flight_preview = snap
                .get("in_flight_preview")
                .filter(|v| !v.is_null())
                .cloned();
            if let Some(recs_val) = snap.get("records").cloned()
                && let Ok(parsed_recs) = serde_json::from_value::<Vec<RolloutRecord>>(recs_val)
            {
                records_opt = Some(parsed_recs);
            }
        }
        let records = match records_opt {
            Some(recs) => {
                // 清空 Sidecar 在 attach 时缓存的旧副本，避免后续重复读取。
                let _ = crate::state::remote::take_or_fetch_remote_records(agent, &sid_str).await;
                recs
            }
            None => crate::state::remote::take_or_fetch_remote_records(agent, &sid_str).await,
        };
        return Ok((
            BindSessionOutput {
                permission_mode: mode,
                pending_gates,
                prompt_selection: None,
                recoverable_goal: None,
                live_running,
                in_flight_preview,
            },
            records,
        ));
    }
    agent.sessions().set_foreground_remote(None);

    let _config_write = agent.inner.config_write_lock.lock().await;
    let _transition = agent.lock_session_transition().await;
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
    if let Some(meta_ws) = records.iter().find_map(|record| match record {
        RolloutRecord::SessionMeta { workspace, .. } => Some(workspace.as_deref()),
        _ => None,
    }) {
        match meta_ws.map(str::trim).filter(|w| !w.is_empty()) {
            // 无归属会话：绑定前切至无工作区态，避免沿用先前项目目录或误报错。
            None => agent.set_unassigned_workspace(),
            Some(workspace) => {
                let target = std::path::Path::new(workspace);
                if !crate::workspace::same_path(target, &agent.workspace()) {
                    if target.is_dir() {
                        agent.set_workspace(target.to_path_buf());
                        agent.set_additional_dirs(Vec::new());
                    } else {
                        // 外部导入或已迁移的历史会话原目录可能已不在本机：回退为无归属安全态，保证仍可打开回放。
                        tracing::warn!(
                            workspace = %workspace,
                            "会话所属工作区目录不存在，回退为无工作区只读/安全运行目录"
                        );
                        agent.set_unassigned_workspace();
                    }
                } else if agent.is_unassigned_workspace() && target.is_dir() {
                    agent.set_workspace(target.to_path_buf());
                }
            }
        }
    }
    // 一次性水合(exec `bootstrap_resume` 同款):preload / prompt 快照 /
    // 未决工具 / 污点 / 动态清单 / 提示词选择统一出自 `SessionLedger` 单源。
    let hydrated = zhuye_core::SessionLedger::hydrate_from_records(id, &records);
    let recorded_mode = records.iter().rev().find_map(|r| match r {
        RolloutRecord::PermissionModeChanged { to, .. } => Some(match to {
            PermissionMode::Bypass => PermissionMode::Prompt,
            other => *other,
        }),
        _ => None,
    });
    // 全新空会话没有落盘权限记录时，沿用当前前台会话的权限与思考强度。
    let fresh = records.is_empty();
    let inherited_mode = fresh
        .then(|| agent.sessions().current_permission_mode())
        .flatten();
    let inherited_effort = fresh
        .then(|| {
            agent
                .current_thread()
                .map(|thread| thread.config().current_effort())
        })
        .flatten();
    let initial_mode = recorded_mode.or(inherited_mode);
    if fresh
        && agent.effective_pinned_effort(Some(id)).is_none()
        && let Some(effort) = inherited_effort
    {
        agent.set_pinned_effort(Some(id), effort);
    }
    agent
        .sessions()
        .rebind_with_recovery(agent, id, hydrated, initial_mode)
        .map_err(|e| HostError {
            msg: format!("rebind_session failed: {e:#}"),
        })?;
    // 切回后台会话时，把停放的插件运行时和 Plan 审批 waiter 装回前台。
    agent.restore_foreground_plugin_mount().await;

    let mode = agent.sessions().current_permission_mode().map_or_else(
        || "auto".to_string(),
        |m| permission_mode_str(m).to_string(),
    );
    let pending_gates = agent.filter_resolved_plan_gates(agent.sessions().pending_interactions());
    let prompt_selection = records
        .iter()
        .rev()
        .find_map(|r| match r {
            RolloutRecord::PromptSelectionChanged { selection } => Some(selection.clone()),
            _ => None,
        })
        .flatten();
    let recoverable_goal = if let Some(live) = agent.goal_snapshot()
        && live.status == zhuye_protocol::GoalStatus::Active
    {
        crate::state::reload::goal::record_entered_goal(agent, id);
        None
    } else {
        super::goal_sidecar::load_recoverable_goal(&base, id, &records)
    };
    Ok((
        BindSessionOutput {
            permission_mode: mode,
            pending_gates,
            prompt_selection,
            recoverable_goal,
            live_running: false,
            in_flight_preview: None,
        },
        records,
    ))
}

/// 把后端 `AgentThread` 绑到指定 session id（远程直通 / 本地回放 → preload → 重建）。
pub async fn bind_session(agent: &MinimalAgent, id: ThreadId) -> HostResult<BindSessionOutput> {
    bind_session_with_records(agent, id)
        .await
        .map(|(out, _)| out)
}

/// 将当前前台会话无损退居后台并恢复到未绑定占位态（切回首页 / 新建会话时调用）。
pub async fn unbind_foreground(agent: &MinimalAgent) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
    agent
        .sessions()
        .unbind_foreground(agent, false)
        .map_err(|e| HostError {
            msg: format!("unbind_foreground failed: {e:#}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MinimalAgent;
    use crate::workspace::same_path;
    use zhuye_config::ZhuyeConfig;
    use zhuye_protocol::RolloutRecorder as _;
    use zhuye_rollout::JsonlRolloutWriter;

    #[tokio::test]
    async fn bind_session_handles_unassigned_and_cross_workspace_sessions() {
        let ws_a = tempfile::tempdir().expect("ws_a");
        let ws_b = tempfile::tempdir().expect("ws_b");
        let agent = MinimalAgent::new_empty_isolated();
        agent.set_workspace(ws_a.path().to_path_buf());
        *agent.inner.cfg.write() = ZhuyeConfig::default();
        agent.install_agent_thread().await;

        let base = sessions_base().expect("isolated sessions base");
        let sid_unassigned = ThreadId::new();
        let writer_u = JsonlRolloutWriter::new(base.clone(), sid_unassigned);
        writer_u
            .record(RolloutRecord::SessionMeta {
                parent_session_id: None,
                session_id: sid_unassigned,
                model: "stub/test".into(),
                started_at: chrono::Utc::now(),
                workspace: Some(String::new()),
            })
            .await
            .expect("write unassigned meta");

        let sid_ws_b = ThreadId::new();
        let writer_b = JsonlRolloutWriter::new(base, sid_ws_b);
        writer_b
            .record(RolloutRecord::SessionMeta {
                parent_session_id: None,
                session_id: sid_ws_b,
                model: "stub/test".into(),
                started_at: chrono::Utc::now(),
                workspace: Some(ws_b.path().display().to_string()),
            })
            .await
            .expect("write ws_b meta");

        // 1) 打开无归属会话：自动进入无工作区态，不再报错拒绝打开。
        bind_session(&agent, sid_unassigned)
            .await
            .expect("bind unassigned session");
        assert!(agent.is_unassigned_workspace());
        assert!(agent.active_workspace().is_none());

        // 2) 打开属于其它现有工作区的会话：自动对齐工作区到目标目录。
        bind_session(&agent, sid_ws_b)
            .await
            .expect("bind ws_b session");
        assert!(!agent.is_unassigned_workspace());
        assert!(same_path(&agent.workspace(), ws_b.path()));

        // 3) 打开工作区目录已不在本机的历史导入会话：回退无工作区态而不阻断回放。
        let sid_missing = ThreadId::new();
        let missing_dir = ws_a.path().join("removed-worktree");
        let writer_m = JsonlRolloutWriter::new(
            sessions_base().expect("isolated sessions base"),
            sid_missing,
        );
        writer_m
            .record(RolloutRecord::SessionMeta {
                parent_session_id: None,
                session_id: sid_missing,
                model: "stub/test".into(),
                started_at: chrono::Utc::now(),
                workspace: Some(missing_dir.display().to_string()),
            })
            .await
            .expect("write missing ws meta");
        bind_session(&agent, sid_missing)
            .await
            .expect("bind session with missing workspace should fall back cleanly");
        assert!(agent.is_unassigned_workspace());
        assert!(agent.active_workspace().is_none());
    }
}
