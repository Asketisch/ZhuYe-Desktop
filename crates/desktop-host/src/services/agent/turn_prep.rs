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

    // 在会话绑定前预先把本轮携带的审批策略固定到目标会话缓存，
    // 使 bind_session 新建/重绑线程立即带上该策略并在 Goal/后台续跑间保持一致。
    let submitted_policy = match &spec.submission.op {
        Op::UserInput {
            thread_settings, ..
        } => thread_settings.approval_policy,
        _ => None,
    };
    let target_tid = spec
        .target_session_id
        .as_deref()
        .map(ThreadId::parse_str)
        .transpose()
        .map_err(|e| HostError {
            msg: format!("会话 ID 无效: {e}"),
        })?;
    if let Some(policy) = submitted_policy {
        agent.set_pinned_approval_policy(target_tid.or_else(|| agent.bound_session_id()), policy);
    }

    // 必须在会话绑定与进入 Goal 模式之前放行 `[sandbox].allow_network`，
    // 否则先写进线程内存的 `GoalController` / 权限态会被 `FullAccess` 引发的热重绑冲掉。
    if submission_requires_full_access_network(&spec.submission) {
        services::connect::ensure_full_access_network(agent).await?;
    }

    if agent.model_registry_ready() {
        let mut need_sync = spec.sync_prefs_even_if_bound;
        if let Some(tid) = target_tid {
            let ws_mismatch = agent
                .thread_workspace()
                .is_some_and(|tw| !services::workspaces::same_path(&tw, &agent.workspace()));
            if agent.bound_session_id() != Some(tid) || ws_mismatch {
                services::sessions::bind_session(agent, tid).await?;
                need_sync = true;
            }
        }
        // bind_session 若提升了既有后台线程（绕过 construct_thread），需再同步一次至当前线程。
        if let Some(policy) = submitted_policy {
            agent.set_pinned_approval_policy(
                target_tid.or_else(|| agent.bound_session_id()),
                policy,
            );
        }
        if need_sync {
            if let Some(mode) = spec.permission_mode.as_deref()
                && let Err(error) = services::agent::set_permission_mode(agent, mode).await
            {
                tracing::warn!(%mode, %error, "提交回合前同步权限模式失败");
            }
            if let Some(sel) = spec.prompt_selection
                && services::prompts::is_prompt_selection_valid(agent, &sel)
                && let Err(error) = services::prompts::prompt_command(
                    agent,
                    PromptAction::Select {
                        selection: Some(sel),
                    },
                )
                .await
            {
                tracing::warn!(%error, "提交回合前同步提示词选择失败");
            }
        }
        if let Some(goal) = spec.pre_submit_goal {
            services::agent::enter_goal_mode(agent, goal, None, None).await?;
        }
    }

    services::agent::submit_submission(agent, spec.submission).await
}
