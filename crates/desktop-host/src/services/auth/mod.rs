//! 提供商网页登录授权状态机与宿主机统一对外服务接口（UI 无关）。

pub mod catalog;
pub mod commit;
#[cfg(test)]
mod flow_tests;
pub mod flows;
pub mod loopback;
pub mod pkce;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub use catalog::{
    AuthMethodKind, AuthMethodOption, MiniMaxSite, StepFunSite, ZhipuSite, auth_methods_for_group,
};
pub use commit::{
    AuthorizedCredentialWrite, apply_authorized_credential_to_config,
    commit_authorized_credentials, remove_group_credential, set_preferred_credential,
};
use flows::CandidateCredential;
use loopback::LoopbackCallbackServer;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const FLOW_TTL_SECS: u64 = 600;

/// 发起网页登录授权的参数。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartProviderAuthRequest {
    pub group_id: String,
    pub preset_id: Option<String>,
    pub method: AuthMethodKind,
    pub custom_host: Option<String>,
    #[serde(default = "default_zh_cn")]
    pub zh_cn: bool,
}

fn default_zh_cn() -> bool {
    true
}

/// 可选导入候选项摘要（经脱敏，不含原始密钥或令牌）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizedAccountCandidate {
    pub candidate_id: String,
    pub label: String,
    pub plan_name: String,
    pub base_url: String,
    pub is_coding_plan: bool,
    pub is_team_plan: bool,
    pub selected_by_default: bool,
}

/// 授权流程当前阶段（供 GPUI 弹窗轮询展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum ProviderAuthStage {
    Initializing,
    AwaitingBrowser {
        authorize_url: String,
        supports_pasted_callback: bool,
        callback_port: Option<u16>,
        pasted_hint: String,
    },
    AwaitingDeviceCode {
        verification_uri: String,
        user_code: String,
        expires_in_secs: u64,
    },
    Exchanging {
        detail: String,
    },
    AwaitingCandidateChoice {
        account_label: String,
        candidates: Vec<AuthorizedAccountCandidate>,
    },
    Succeeded {
        labels: Vec<String>,
        plan: Option<String>,
        updated_group_id: String,
        message: String,
    },
    Failed {
        error: String,
    },
    Canceled,
}

/// 单次授权会话对外快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAuthStatus {
    pub flow_id: String,
    pub group_id: String,
    pub method: AuthMethodKind,
    pub state: ProviderAuthStage,
}

struct AuthFlowEntry {
    group_id: String,
    preset_id: Option<String>,
    zh_cn: bool,
    cancel: CancellationToken,
    status: Mutex<ProviderAuthStatus>,
    loopback: Mutex<Option<Arc<LoopbackCallbackServer>>>,
    pending_candidates: Mutex<Vec<CandidateCredential>>,
}

static AUTH_FLOWS: Lazy<RwLock<HashMap<String, Arc<AuthFlowEntry>>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// 启动一次浏览器登录授权会话，立即返回 `flow_id` 供 UI 观察并等待浏览器地址出现。
pub fn start_provider_auth(
    agent: MinimalAgent,
    req: StartProviderAuthRequest,
) -> HostResult<ProviderAuthStatus> {
    let flow_id = format!("auth-{}", uuid::Uuid::new_v4());
    let initial = ProviderAuthStatus {
        flow_id: flow_id.clone(),
        group_id: req.group_id.clone(),
        method: req.method.clone(),
        state: ProviderAuthStage::Initializing,
    };
    let cancel = CancellationToken::new();
    let entry = Arc::new(AuthFlowEntry {
        group_id: req.group_id.clone(),
        preset_id: req.preset_id.clone(),
        zh_cn: req.zh_cn,
        cancel: cancel.clone(),
        status: Mutex::new(initial.clone()),
        loopback: Mutex::new(None),
        pending_candidates: Mutex::new(Vec::new()),
    });

    AUTH_FLOWS.write().insert(flow_id.clone(), entry.clone());

    agent.clone().spawn_task(async move {
        let timeout_fut = tokio::time::sleep(Duration::from_secs(FLOW_TTL_SECS));
        tokio::pin!(timeout_fut);

        tokio::select! {
            _ = &mut timeout_fut => {
                cancel.cancel();
                update_stage_if_active(&entry, ProviderAuthStage::Failed {
                    error: "授权等待已超时（超过 10 分钟），请重新发起登录".into(),
                });
            }
            _ = drive_auth_flow(agent.clone(), entry.clone(), req) => {}
        }

        if let Some(lb) = entry.loopback.lock().take() {
            lb.shutdown();
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
        AUTH_FLOWS.write().remove(&flow_id);
    });

    Ok(initial)
}

/// 查询指定授权会话当前状态。
pub fn poll_provider_auth(flow_id: &str) -> Option<ProviderAuthStatus> {
    let entry = AUTH_FLOWS.read().get(flow_id).cloned()?;
    Some(entry.status.lock().clone())
}

/// 在浏览器无法跳转回本机时，由用户粘贴最终回调 URL 完成授权。
pub fn submit_provider_auth_callback(flow_id: &str, pasted_url: &str) -> HostResult<()> {
    let entry = AUTH_FLOWS
        .read()
        .get(flow_id)
        .cloned()
        .ok_or_else(|| HostError {
            msg: "当前授权会话已结束或不存在".into(),
        })?;
    let lb = entry.loopback.lock().clone().ok_or_else(|| HostError {
        msg: "当前授权方式不使用本地回环回调".into(),
    })?;
    lb.submit_pasted_url(pasted_url)
}

/// 当同一账号下探测出多个可用方案时，由用户确认导入哪些候选项。
pub async fn confirm_provider_auth_candidates(
    agent: &MinimalAgent,
    flow_id: &str,
    candidate_ids: &[String],
) -> HostResult<ProviderAuthStatus> {
    let entry = AUTH_FLOWS
        .read()
        .get(flow_id)
        .cloned()
        .ok_or_else(|| HostError {
            msg: "当前授权会话已结束或不存在".into(),
        })?;
    let writes: Vec<AuthorizedCredentialWrite> = {
        let candidates = entry.pending_candidates.lock();
        candidates
            .iter()
            .filter(|c| candidate_ids.iter().any(|id| id == &c.candidate_id))
            .map(|c| c.write.clone())
            .collect()
    };
    let plan_name = {
        let candidates = entry.pending_candidates.lock();
        candidates
            .iter()
            .find(|c| candidate_ids.iter().any(|id| id == &c.candidate_id))
            .map(|c| c.plan_name.clone())
    };
    if writes.is_empty() {
        return Err(HostError {
            msg: "请至少勾选一个要导入的账号方案".into(),
        });
    }
    let labels = commit_authorized_credentials(
        agent,
        &entry.group_id,
        entry.preset_id.as_deref(),
        &writes,
        entry.zh_cn,
    )
    .await?;
    entry.pending_candidates.lock().clear();
    let stage = ProviderAuthStage::Succeeded {
        message: format!("已成功授权并写入 {} 个账号凭据", labels.len()),
        labels,
        plan: plan_name,
        updated_group_id: entry.group_id.clone(),
    };
    update_stage_if_active(&entry, stage);
    Ok(entry.status.lock().clone())
}

/// 取消指定授权会话并释放本地回环监听端口。
pub fn cancel_provider_auth(flow_id: &str) {
    if let Some(entry) = AUTH_FLOWS.read().get(flow_id).cloned() {
        entry.cancel.cancel();
        if let Some(lb) = entry.loopback.lock().take() {
            lb.shutdown();
        }
        update_stage_if_active(&entry, ProviderAuthStage::Canceled);
    }
}

async fn drive_auth_flow(
    agent: MinimalAgent,
    entry: Arc<AuthFlowEntry>,
    req: StartProviderAuthRequest,
) {
    let cancel = entry.cancel.clone();
    let result: Result<Vec<CandidateCredential>, String> = match &req.method {
        AuthMethodKind::ZhipuBrowser { site } => {
            flows::zhipu::run_zhipu_flow(
                *site,
                &flows::zhipu::ZhipuEndpoints::default(),
                &cancel,
                |st| update_stage_if_active(&entry, st),
            )
            .await
        }
        AuthMethodKind::StepFunBrowser { site } => {
            flows::stepfun::run_stepfun_flow(
                *site,
                &flows::stepfun::StepFunEndpoints::default(),
                &cancel,
                |st| update_stage_if_active(&entry, st),
            )
            .await
        }
        AuthMethodKind::MiniMaxDevice { site } => flows::minimax::run_minimax_device_flow(
            *site,
            &flows::minimax::MiniMaxEndpoints::default(),
            &cancel,
            |st| update_stage_if_active(&entry, st),
        )
        .await
        .map(|c| vec![c]),
        AuthMethodKind::XiaomiMimoBrowser => {
            flows::mimo::run_mimo_flow(&flows::mimo::MimoEndpoints::default(), &cancel, |st| {
                update_stage_if_active(&entry, st)
            })
            .await
        }
        AuthMethodKind::CursorBrowser => flows::cursor::run_cursor_flow(
            &flows::cursor::CursorEndpoints::default(),
            &cancel,
            |st| update_stage_if_active(&entry, st),
        )
        .await
        .map(|c| vec![c]),
        AuthMethodKind::OpenAIChatGptOAuth => flows::openai_oauth::run_openai_oauth_flow(
            &flows::openai_oauth::OpenAIOAuthEndpoints::default(),
            &cancel,
            |st| update_stage_if_active(&entry, st),
            |lb| *entry.loopback.lock() = Some(lb),
        )
        .await
        .map(|c| vec![c]),
        AuthMethodKind::GitHubCopilotDevice => {
            let endpoints = flows::copilot::CopilotEndpoints::for_host(req.custom_host.as_deref());
            flows::copilot::run_copilot_device_flow(&endpoints, &cancel, |st| {
                update_stage_if_active(&entry, st)
            })
            .await
            .map(|c| vec![c])
        }
        AuthMethodKind::OpenRouterPkce => flows::openrouter::run_openrouter_pkce_flow(
            &flows::openrouter::OpenRouterEndpoints::default(),
            &cancel,
            |st| update_stage_if_active(&entry, st),
            |lb| *entry.loopback.lock() = Some(lb),
        )
        .await
        .map(|c| vec![c]),
    };

    if entry.cancel.is_cancelled() {
        update_stage_if_active(&entry, ProviderAuthStage::Canceled);
        return;
    }

    match result {
        Err(err) => {
            update_stage_if_active(&entry, ProviderAuthStage::Failed { error: err });
        }
        Ok(candidates) if candidates.len() > 1 => {
            let summaries = candidates
                .iter()
                .map(|c| AuthorizedAccountCandidate {
                    candidate_id: c.candidate_id.clone(),
                    label: c.label.clone(),
                    plan_name: c.plan_name.clone(),
                    base_url: c.base_url.clone(),
                    is_coding_plan: c.is_coding_plan,
                    is_team_plan: c.is_team_plan,
                    selected_by_default: c.selected_by_default,
                })
                .collect();
            let account_label = candidates
                .first()
                .map(|c| c.label.clone())
                .unwrap_or_default();
            *entry.pending_candidates.lock() = candidates;
            update_stage_if_active(
                &entry,
                ProviderAuthStage::AwaitingCandidateChoice {
                    account_label,
                    candidates: summaries,
                },
            );
        }
        Ok(candidates) => {
            let plan = candidates.first().map(|c| c.plan_name.clone());
            let writes: Vec<AuthorizedCredentialWrite> =
                candidates.into_iter().map(|c| c.write).collect();
            match commit_authorized_credentials(
                &agent,
                &req.group_id,
                req.preset_id.as_deref(),
                &writes,
                req.zh_cn,
            )
            .await
            {
                Ok(labels) => {
                    let msg = match (labels.first(), plan.as_deref().filter(|p| !p.is_empty())) {
                        (Some(l), Some(p)) => format!("已成功授权账号 {l}（{p}）"),
                        (Some(l), None) => format!("已成功授权账号 {l}"),
                        (None, _) => "授权成功".into(),
                    };
                    update_stage_if_active(
                        &entry,
                        ProviderAuthStage::Succeeded {
                            labels,
                            plan,
                            updated_group_id: req.group_id.clone(),
                            message: msg,
                        },
                    );
                }
                Err(e) => {
                    update_stage_if_active(&entry, ProviderAuthStage::Failed { error: e.msg });
                }
            }
        }
    }
}

fn update_stage_if_active(entry: &AuthFlowEntry, next: ProviderAuthStage) {
    let mut guard = entry.status.lock();
    if matches!(
        guard.state,
        ProviderAuthStage::Succeeded { .. }
            | ProviderAuthStage::Failed { .. }
            | ProviderAuthStage::Canceled
    ) {
        return;
    }
    guard.state = next;
}
