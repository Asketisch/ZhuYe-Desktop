//! 桌面回合提交前宿主机统一预备流水线。
//!
//! 将网络沙箱放行、会话绑定、权限与提示词同步及 Goal 模式初始化收拢为单次顺序操作，
//! 避免先建绑再切换 `FullAccess` 触发二次热重绑而丢失内存中的 `GoalController` 状态。

use std::time::Duration;

use zhuye_protocol::{ApprovalPolicy, Op, PromptAction, PromptSelection, Submission, ThreadId};

use crate::error::{HostError, HostResult};
use crate::services;
use crate::state::MinimalAgent;

const INSTALL_WAIT_TIMEOUT: Duration = Duration::from_secs(25);

/// 预备并提交单轮用户输入所需的完整宿主上下文参数。
#[derive(Debug, Clone)]
pub struct PreparedTurnSpec {
    pub target_session_id: Option<String>,
    pub permission_mode: Option<String>,
    pub prompt_selection: Option<PromptSelection>,
    pub sync_prefs_even_if_bound: bool,
    pub pre_submit_goal: Option<String>,
    pub submission: Submission,
}

/// 判定本次提交是否要求开启 `FullAccess` 出站网络。
pub fn submission_requires_full_access_network(submission: &Submission) -> bool {
    matches!(
        &submission.op,
        Op::UserInput {
            thread_settings, ..
        } if thread_settings.approval_policy == Some(ApprovalPolicy::FullAccess)
    )
}

/// 在宿主机侧有序完成安装等待、`FullAccess` 网络放行、会话绑定、策略/目标预置并提交回合。
pub async fn prepare_and_submit_turn(
    agent: &MinimalAgent,
    spec: PreparedTurnSpec,
) -> HostResult<String> {
    agent.wait_until_installed(INSTALL_WAIT_TIMEOUT).await;

    if !agent.model_registry_ready() {
        if let Some(reason) = agent.degraded_reason() {
            return Err(HostError { msg: reason });
        }
        if agent.is_install_started() {
            return Err(HostError {
                msg: "Agent 引擎尚未就绪，请稍后重试".to_string(),
            });
        }
    }

    // 必须在会话绑定与进入 Goal 模式之前放行 `[sandbox].allow_network`，
    // 否则先写进线程内存的 `GoalController` / 权限态会被 `FullAccess` 引发的热重绑冲掉。
    if submission_requires_full_access_network(&spec.submission) {
        let _ = services::connect::ensure_full_access_network(agent).await;
    }

    if agent.model_registry_ready() {
        let mut need_sync = spec.sync_prefs_even_if_bound;
        if let Some(sid_str) = spec.target_session_id.as_deref() {
            let tid = ThreadId::parse_str(sid_str).map_err(|e| HostError {
                msg: format!("会话 ID 无效: {e}"),
            })?;
            let ws_mismatch = agent
                .thread_workspace()
                .is_some_and(|tw| !services::workspaces::same_path(&tw, &agent.workspace()));
            if agent.bound_session_id() != Some(tid) || ws_mismatch {
                services::sessions::bind_session(agent, tid).await?;
                need_sync = true;
            }
        }
        if need_sync {
            if let Some(mode) = spec.permission_mode.as_deref() {
                let _ = services::agent::set_permission_mode(agent, mode).await;
            }
            if let Some(sel) = spec.prompt_selection
                && services::prompts::is_prompt_selection_valid(agent, &sel)
            {
                let _ = services::prompts::prompt_command(
                    agent,
                    PromptAction::Select {
                        selection: Some(sel),
                    },
                )
                .await;
            }
        }
        if let Some(goal) = spec.pre_submit_goal {
            services::agent::enter_goal_mode(agent, goal, None, None).await?;
        }
    }

    services::agent::submit_submission(agent, spec.submission).await
}
