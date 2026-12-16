//! 桌面回合提交前宿主机统一预备流水线。
//!
//! 将网络沙箱放行、会话绑定（含未绑定活跃 SSH 远端工作区的首轮懒建连）、
//! 权限与提示词同步及 Goal 模式初始化收拢为单次顺序操作，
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

/// 回合预备与提交完成后的宿主绑定结果（用于前端同步延迟生成的远端会话 ID）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedTurnResult {
    /// 已提交的 `Submission.id`。
    pub submission_id: String,
    /// 本次提交生效的真实会话 ID（若经 SSH 懒建连则为新产生的远端 UUID）。
    pub bound_session_id: Option<String>,
    /// 若提交目标为远程 SSH 会话，携带其所属主机名。
    pub remote_host: Option<String>,
    /// 若提交目标为远程 SSH 会话，携带其远端工作目录。
    pub remote_cwd: Option<String>,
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
    prepare_and_submit_turn_with_result(agent, spec)
        .await
        .map(|res| res.submission_id)
}

/// 同 [`prepare_and_submit_turn`]，额外返回真实绑定的会话与远端目标信息。
pub async fn prepare_and_submit_turn_with_result(
    agent: &MinimalAgent,
    spec: PreparedTurnSpec,
) -> HostResult<PreparedTurnResult> {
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

    if let Some(tid) = target_tid {
        let tid_str = tid.to_string();
        if crate::state::remote::is_remote_session(agent, &tid_str).await {
            let mut need_sync = spec.sync_prefs_even_if_bound;
            if agent.foreground_remote_session().as_deref() != Some(tid_str.as_str()) {
                services::sessions::bind_session(agent, tid).await?;
                need_sync = true;
            }
            return finish_remote_submit(agent, spec, tid_str, need_sync).await;
        }
    } else if let Some(active_sid) = agent.foreground_remote_session() {
        let sync_prefs = spec.sync_prefs_even_if_bound;
        return finish_remote_submit(agent, spec, active_sid, sync_prefs).await;
    } else if let Some((host, cwd)) = agent.foreground_remote_workspace() {
        // 未绑定活跃远端工作区：首条消息触发 SSH `zhuye serve` 懒建连与绑定。
        let remote_sid = services::connect::remote_connect(agent, &host, &cwd).await?;
        services::connect::remote_bind(agent, &remote_sid).await?;
        return finish_remote_submit(agent, spec, remote_sid, true).await;
    }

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
            sync_turn_prefs(
                agent,
                spec.permission_mode.as_deref(),
                spec.prompt_selection,
            )
            .await;
        }
        if let Some(goal) = spec.pre_submit_goal {
            services::agent::enter_goal_mode(agent, goal, None, None).await?;
        }
    }

    let submission_id = services::agent::submit_submission(agent, spec.submission).await?;
    Ok(PreparedTurnResult {
        submission_id,
        bound_session_id: agent.bound_session_id().map(|id| id.to_string()),
        remote_host: None,
        remote_cwd: None,
    })
}

async fn finish_remote_submit(
    agent: &MinimalAgent,
    mut spec: PreparedTurnSpec,
    remote_sid: String,
    need_sync: bool,
) -> HostResult<PreparedTurnResult> {
    let ws = agent
        .foreground_remote_workspace()
        .or_else(|| agent.remote_session_workspace(&remote_sid));
    let (remote_host, remote_cwd) = match ws {
        Some((h, cwd)) => (Some(h), Some(cwd)),
        None => (None, None),
    };
    if spec
        .submission
        .workspace
        .as_deref()
        .map(str::trim)
        .is_none_or(str::is_empty)
        && let Some(ref cwd) = remote_cwd
    {
        spec.submission.workspace = Some(cwd.clone());
    }
    if need_sync {
        sync_turn_prefs(
            agent,
            spec.permission_mode.as_deref(),
            spec.prompt_selection,
        )
        .await;
    }
    if let Some(goal) = spec.pre_submit_goal {
        services::agent::enter_goal_mode(agent, goal, None, None).await?;
    }
    let submission_id = services::agent::submit_submission(agent, spec.submission).await?;
    Ok(PreparedTurnResult {
        submission_id,
        bound_session_id: Some(remote_sid),
        remote_host,
        remote_cwd,
    })
}

async fn sync_turn_prefs(
    agent: &MinimalAgent,
    permission_mode: Option<&str>,
    prompt_selection: Option<PromptSelection>,
) {
    if let Some(mode) = permission_mode
        && let Err(error) = services::agent::set_permission_mode(agent, mode).await
    {
        tracing::warn!(%mode, %error, "提交回合前同步权限模式失败");
    }
    if let Some(sel) = prompt_selection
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
