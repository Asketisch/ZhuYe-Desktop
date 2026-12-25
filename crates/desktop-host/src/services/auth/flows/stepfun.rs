//! 阶跃星辰（StepFun / StepCode 国内与国际站）网页登录授权流程。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zhuye_config::QuotaConfig;
use zhuye_llm::QuotaSource;

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::StepFunSite;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::pkce::random_hex;

const CLIENT_VERSION: &str = "1.0.1";
const USER_AGENT_VALUE: &str = "StepCode/1.0.1";

/// 可注入测试 mock 地址的 StepFun 端点配置。
#[derive(Debug, Clone)]
pub struct StepFunEndpoints {
    pub cn_auth_base: String,
    pub cn_plan_base: String,
    pub cn_payg_base: String,
    pub global_auth_base: String,
    pub global_plan_base: String,
    pub global_payg_base: String,
    pub poll_floor_secs: u64,
}

impl Default for StepFunEndpoints {
    fn default() -> Self {
        Self {
            cn_auth_base: "https://platform.stepfun.com".into(),
            cn_plan_base: "https://api.stepfun.com/step_plan/v1".into(),
            cn_payg_base: "https://api.stepfun.com/v1".into(),
            global_auth_base: "https://platform.stepfun.ai".into(),
            global_plan_base: "https://api.stepfun.ai/step_plan/v1".into(),
            global_payg_base: "https://api.stepfun.ai/v1".into(),
            poll_floor_secs: 2,
        }
    }
}

impl StepFunEndpoints {
    fn site_urls(&self, site: StepFunSite) -> (&str, &str, &str, &str) {
        match site {
            StepFunSite::Cn => (
                &self.cn_auth_base,
                &self.cn_plan_base,
                &self.cn_payg_base,
                "step_plan",
            ),
            StepFunSite::Global => (
                &self.global_auth_base,
                &self.global_plan_base,
                &self.global_payg_base,
                "step_plan_oversea",
            ),
        }
    }
}

#[derive(Deserialize)]
struct CliLoginInitReply {
    flow_id: String,
    #[serde(default)]
    poll_interval_sec: u64,
}

#[derive(Deserialize)]
struct CliLoginCred {
    #[serde(default)]
    api_key: String,
}

#[derive(Deserialize)]
struct CliLoginPollReply {
    #[serde(default)]
    state: String,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    uid: Option<String>,
    #[serde(default)]
    credential: Option<CliLoginCred>,
}

/// 发起 StepFun 浏览器授权并自动探测 Step Plan 与按量账户。
pub async fn run_stepfun_flow<F>(
    site: StepFunSite,
    endpoints: &StepFunEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<Vec<CandidateCredential>, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = crate::http_client::shared_20s();

    let (auth_base, plan_base, payg_base, profile) = endpoints.site_urls(site);
    let auth_base = auth_base.trim_end_matches('/');
    let plan_base = plan_base.trim_end_matches('/');
    let payg_base = payg_base.trim_end_matches('/');

    let poll_token = random_hex(32);
    let poll_auth = format!("Bearer {poll_token}");
    let init_url = format!("{auth_base}/api/stdhttp/v1/cli-login/init");
    let platform_tag = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);

    let init_resp = http
        .post(&init_url)
        .header("Accept", "application/json")
        .header("Authorization", &poll_auth)
        .header("User-Agent", USER_AGENT_VALUE)
        .json(&serde_json::json!({
            "profile": profile,
            "origin": auth_base,
            "client": { "name": "stepcode", "version": CLIENT_VERSION, "platform": platform_tag }
        }))
        .send()
        .await
        .map_err(|e| format!("发起 StepFun 授权请求失败: {e}"))?;
    let init_status = init_resp.status();
    let init_body = init_resp
        .bytes()
        .await
        .map_err(|e| format!("读取 StepFun 初始化响应失败: {e}"))?;
    if !init_status.is_success() {
        let preview = String::from_utf8_lossy(&init_body);
        return Err(format!(
            "StepFun 登录初始化失败 (HTTP {}): {}",
            init_status.as_u16(),
            preview.chars().take(200).collect::<String>()
        ));
    }
    let init: CliLoginInitReply = serde_json::from_slice(&init_body)
        .map_err(|e| format!("解析 StepFun 初始化响应失败: {e}"))?;
    if init.flow_id.trim().is_empty() {
        return Err("StepFun 未返回有效的 flow_id".into());
    }

    let mut auth_u = url::Url::parse(&format!("{auth_base}/cli-login-remote"))
        .map_err(|e| format!("构造 StepFun 登录地址失败: {e}"))?;
    auth_u
        .query_pairs_mut()
        .append_pair("flow_id", init.flow_id.trim());
    let authorize_url = auth_u.to_string();
    on_stage(ProviderAuthStage::AwaitingBrowser {
        authorize_url,
        supports_pasted_callback: false,
        callback_port: None,
        pasted_hint: String::new(),
    });

    let interval = Duration::from_secs(init.poll_interval_sec.max(endpoints.poll_floor_secs));
    let encoded_fid: String =
        url::form_urlencoded::byte_serialize(init.flow_id.trim().as_bytes()).collect();
    let poll_url = format!("{auth_base}/api/stdhttp/v1/cli-login/poll/{encoded_fid}");

    let mut errors = 0u32;
    let (api_key, uid) = loop {
        if !interval.is_zero() {
            tokio::select! {
                _ = cancel.cancelled() => return Err("授权已取消".into()),
                _ = tokio::time::sleep(interval) => {}
            }
        } else if cancel.is_cancelled() {
            return Err("授权已取消".into());
        }

        let resp = match http
            .get(&poll_url)
            .header("Accept", "application/json")
            .header("Authorization", &poll_auth)
            .header("User-Agent", USER_AGENT_VALUE)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                errors += 1;
                if errors >= 5 {
                    return Err(format!("轮询 StepFun 登录状态失败: {e}"));
                }
                continue;
            }
        };
        let status = resp.status();
        let bytes = crate::http_client::read_bounded_bytes(
            resp,
            crate::http_client::DEFAULT_JSON_MAX_BYTES,
        )
        .await
        .unwrap_or_default();
        if !status.is_success() {
            let code = status.as_u16();
            if code == 408 || code == 429 || code >= 500 {
                errors += 1;
                if errors >= 5 {
                    return Err(format!("StepFun 登录轮询失败 (HTTP {code})"));
                }
                continue;
            }
            return Err(format!("StepFun 登录轮询失败 (HTTP {code})"));
        }
        errors = 0;
        let poll: CliLoginPollReply = serde_json::from_slice(&bytes)
            .map_err(|e| format!("解析 StepFun 登录状态失败: {e}"))?;
        match poll.state.as_str() {
            "pending" | "" => continue,
            "failed" => {
                let msg = if poll.reason.as_deref() == Some("denied") {
                    "网页端已拒绝本次 StepFun 登录"
                } else {
                    "StepFun 网页端登录未完成"
                };
                return Err(msg.into());
            }
            "ready" => {
                let key = poll
                    .credential
                    .map(|c| c.api_key.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "StepFun 登录成功但未返回 api_key".to_string())?;
                break (key, poll.uid.filter(|s| !s.trim().is_empty()));
            }
            other => return Err(format!("StepFun 登录返回未知状态: {other}")),
        }
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "网页授权成功，正在识别 Step Plan 与账户余额…".into(),
    });

    let account_label = uid.unwrap_or_else(|| match site {
        StepFunSite::Cn => "StepFun 国内账号".into(),
        StepFunSite::Global => "StepFun Global".into(),
    });

    let mut extra_headers = BTreeMap::new();
    extra_headers.insert("x-step-client".into(), "stepcode-desktop".into());
    extra_headers.insert("x-step-client-version".into(), CLIENT_VERSION.into());
    extra_headers.insert("User-Agent".into(), USER_AGENT_VALUE.into());

    let plan_active = probe_plan_active(&http, plan_base, &api_key).await;
    let payg_ok = probe_payg_ok(&http, payg_base, &api_key).await;

    let site_tag = if site == StepFunSite::Cn {
        "国内"
    } else {
        "Global"
    };
    let mut candidates = Vec::new();
    candidates.push(CandidateCredential {
        candidate_id: format!(
            "step-plan-{}",
            if site == StepFunSite::Cn {
                "cn"
            } else {
                "global"
            }
        ),
        label: account_label.clone(),
        plan_name: format!("Step Plan（{site_tag}）"),
        base_url: plan_base.to_string(),
        is_coding_plan: true,
        is_team_plan: false,
        selected_by_default: plan_active || !payg_ok,
        write: AuthorizedCredentialWrite {
            label: account_label.clone(),
            api_key: api_key.clone(),
            base_url: Some(plan_base.to_string()),
            endpoint: Some("openai"),
            responses_api: None,
            model: None,
            auth_mode: None,
            quota: Some(QuotaConfig {
                window_secs: 18000,
                max_tokens: 0,
                check_via: Some(QuotaSource::Stepfun),
            }),
            extra_headers: extra_headers.clone(),
            oauth_secret: None,
            group_base_url_override: Some(plan_base.to_string()),
        },
    });

    if payg_ok && !plan_active {
        candidates.push(CandidateCredential {
            candidate_id: format!(
                "step-payg-{}",
                if site == StepFunSite::Cn {
                    "cn"
                } else {
                    "global"
                }
            ),
            label: format!("{account_label} · 按量付费"),
            plan_name: format!("按量付费 API（{site_tag}）"),
            base_url: payg_base.to_string(),
            is_coding_plan: false,
            is_team_plan: false,
            selected_by_default: true,
            write: AuthorizedCredentialWrite {
                label: format!("{account_label} · 按量付费"),
                api_key,
                base_url: Some(payg_base.to_string()),
                endpoint: Some("openai"),
                responses_api: None,
                model: None,
                auth_mode: None,
                quota: Some(QuotaConfig {
                    window_secs: 3600,
                    max_tokens: 0,
                    check_via: Some(QuotaSource::Stepfun),
                }),
                extra_headers,
                oauth_secret: None,
                group_base_url_override: Some(payg_base.to_string()),
            },
        });
    }

    Ok(candidates)
}

async fn probe_plan_active(http: &reqwest::Client, plan_base: &str, api_key: &str) -> bool {
    let url = format!("{plan_base}/usage");
    let Ok(resp) = http
        .get(url)
        .header("Accept", "application/json")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("User-Agent", USER_AGENT_VALUE)
        .send()
        .await
    else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(v) = resp.json::<Value>().await else {
        return false;
    };
    let family = v
        .get("plan")
        .and_then(|p| p.get("family"))
        .and_then(Value::as_str)
        .unwrap_or("none");
    let allowed = v
        .get("quota")
        .and_then(|q| q.get("allowed"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    family != "none" || allowed
}

async fn probe_payg_ok(http: &reqwest::Client, payg_base: &str, api_key: &str) -> bool {
    let url = format!("{payg_base}/accounts");
    let Ok(resp) = http
        .get(url)
        .header("Accept", "application/json")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("User-Agent", USER_AGENT_VALUE)
        .send()
        .await
    else {
        return false;
    };
    resp.status().is_success()
}

#[cfg(test)]
#[path = "stepfun_tests.rs"]
mod tests;
