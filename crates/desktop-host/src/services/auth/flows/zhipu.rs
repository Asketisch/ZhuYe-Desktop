//! 智谱 AI（BigModel 国内 / Z.ai 海外）网页登录授权与 GLM Coding Plan 自动探测。

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zhuye_config::QuotaConfig;
use zhuye_llm::QuotaSource;

pub use super::zhipu_api::ZhipuEndpoints;
use super::zhipu_api::{
    CliInitData, CliPollData, CliPollUser, CustomerInfoData, call_envelope,
    check_personal_coding_plan, ensure_project_api_key, is_retryable_poll_error, origin_of_url,
    rewrite_authorize_url,
};
use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::ZhipuSite;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::pkce::{ensure_persisted_uuid, random_hex};

const DEVICE_MID_FILE: &str = "zhipu-device-mid";

/// 执行智谱/Z.ai 网页授权并探测个人与团队席位凭据。
pub async fn run_zhipu_flow<F>(
    site: ZhipuSite,
    endpoints: &ZhipuEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<Vec<CandidateCredential>, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))?;
    let device_mid = ensure_persisted_uuid(DEVICE_MID_FILE, false);
    // CLI OAuth 初始化与轮询接口要求携带随机 32 字节（64 位 hex）Bearer 轮询密钥。
    let poll_auth = format!("Bearer {}", random_hex(32));

    let init_url = format!(
        "{}/api/v1/oauth/cli/init",
        endpoints.zcode_api.trim_end_matches('/')
    );
    let init_val = call_envelope(
        &http,
        reqwest::Method::POST,
        &init_url,
        Some(&poll_auth),
        Some(&device_mid),
        &[],
        Some(serde_json::json!({ "provider": site.api_provider_name() })),
    )
    .await?;
    let init: CliInitData =
        serde_json::from_value(init_val).map_err(|e| format!("解析智谱授权初始化响应失败: {e}"))?;
    if init.flow_id.is_empty() || init.authorize_url.is_empty() {
        return Err("智谱授权服务未返回有效的 authorize_url".into());
    }
    let authorize_url = rewrite_authorize_url(
        &init.authorize_url,
        &endpoints.zcode_api,
        site.api_provider_name(),
    )?;

    on_stage(ProviderAuthStage::AwaitingBrowser {
        authorize_url,
        supports_pasted_callback: false,
        callback_port: None,
        pasted_hint: String::new(),
    });

    let poll_url = format!(
        "{}/api/v1/oauth/cli/poll/{}",
        endpoints.zcode_api.trim_end_matches('/'),
        init.flow_id
    );
    let interval = Duration::from_secs(init.poll_interval_sec.max(endpoints.poll_floor_secs));
    let poll_data =
        poll_until_ready(&http, &poll_url, &poll_auth, &device_mid, interval, cancel).await?;

    on_stage(ProviderAuthStage::Exchanging {
        detail: "网页授权已通过，正在探测 GLM Coding Plan 与项目密钥…".into(),
    });

    let who = format_user_label(poll_data.user.as_ref(), site);
    let (biz_api, auth_header, lang) =
        resolve_business_auth(site, endpoints, &http, &device_mid, &poll_data).await?;

    let customer_url = format!("{biz_api}/api/biz/customer/getCustomerInfo");
    let info_val = call_envelope(
        &http,
        reqwest::Method::GET,
        &customer_url,
        Some(&auth_header),
        None,
        &[("Set-Language", lang)],
        None,
    )
    .await?;
    let customer: CustomerInfoData =
        serde_json::from_value(info_val).map_err(|e| format!("解析账号组织信息失败: {e}"))?;

    let mut candidates = collect_candidates(
        &http,
        site,
        endpoints,
        &biz_api,
        &auth_header,
        lang,
        &who,
        &customer,
    )
    .await?;

    if candidates.is_empty() {
        return Err("未能从当前智谱账号获取到可用项目或 API Key，请在控制台确认权限后重试".into());
    }
    // 若同时存在 Coding Plan（个人或团队）与普通余额 Key，优先收敛有效套餐候选项。
    if candidates.iter().any(|c| c.is_coding_plan) {
        candidates.retain(|c| c.is_coding_plan);
    }
    Ok(candidates)
}

async fn poll_until_ready(
    http: &reqwest::Client,
    poll_url: &str,
    poll_auth: &str,
    device_mid: &str,
    interval: Duration,
    cancel: &CancellationToken,
) -> Result<CliPollData, String> {
    let mut consecutive_errors = 0u32;
    loop {
        if !interval.is_zero() {
            tokio::select! {
                _ = cancel.cancelled() => return Err("授权已取消".into()),
                _ = tokio::time::sleep(interval) => {}
            }
        } else if cancel.is_cancelled() {
            return Err("授权已取消".into());
        }

        let res = call_envelope(
            http,
            reqwest::Method::GET,
            poll_url,
            Some(poll_auth),
            Some(device_mid),
            &[],
            None,
        )
        .await;
        let data_val = match res {
            Ok(v) => {
                consecutive_errors = 0;
                v
            }
            Err(e) => {
                if !is_retryable_poll_error(&e) {
                    return Err(e);
                }
                consecutive_errors += 1;
                if consecutive_errors >= 5 {
                    return Err(format!("轮询授权状态连续失败: {e}"));
                }
                continue;
            }
        };
        let poll: CliPollData =
            serde_json::from_value(data_val).map_err(|e| format!("解析轮询状态失败: {e}"))?;
        match poll.status.to_ascii_lowercase().as_str() {
            "ready" | "completed" | "success" => return Ok(poll),
            "pending" | "waiting" | "" => continue,
            "expired" => return Err("登录授权二维码或链接已过期，请重新发起".into()),
            "denied" | "rejected" | "canceled" | "cancelled" | "failed" => {
                return Err("网页端已拒绝或取消本次登录授权".into());
            }
            other => return Err(format!("网页授权返回未知状态: {other}")),
        }
    }
}

async fn resolve_business_auth(
    site: ZhipuSite,
    endpoints: &ZhipuEndpoints,
    http: &reqwest::Client,
    device_mid: &str,
    poll: &CliPollData,
) -> Result<(String, String, &'static str), String> {
    match site {
        ZhipuSite::BigModel => {
            let tok = poll
                .bigmodel
                .as_ref()
                .map(|b| b.access_token.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "智谱授权返回缺少 bigmodel.accessToken".to_string())?;
            Ok((
                endpoints.bigmodel_biz_api.trim_end_matches('/').to_string(),
                tok.to_string(),
                "zh",
            ))
        }
        ZhipuSite::Zai => {
            let biz = endpoints.zai_biz_api.trim_end_matches('/').to_string();
            if let Some(tok) = poll
                .zai
                .as_ref()
                .map(|z| z.access_token.trim())
                .filter(|s| !s.is_empty())
            {
                return Ok((biz, format!("Bearer {tok}"), "en"));
            }
            let session_tok = poll.token.trim();
            if session_tok.is_empty() {
                return Err("Z.ai 授权返回缺少可用会话令牌".into());
            }
            let login_url = format!("{biz}/api/auth/z/login");
            let val = call_envelope(
                http,
                reqwest::Method::POST,
                &login_url,
                Some(&format!("Bearer {session_tok}")),
                Some(device_mid),
                &[("Set-Language", "en")],
                Some(serde_json::json!({})),
            )
            .await?;
            let exchanged = val
                .get("accessToken")
                .or_else(|| val.get("token"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(session_tok);
            Ok((biz, format!("Bearer {exchanged}"), "en"))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn collect_candidates(
    http: &reqwest::Client,
    site: ZhipuSite,
    endpoints: &ZhipuEndpoints,
    biz_api: &str,
    auth_header: &str,
    lang: &str,
    who: &str,
    customer: &CustomerInfoData,
) -> Result<Vec<CandidateCredential>, String> {
    let mut out = Vec::new();
    let mut personal_org_proj: Option<(String, String)> = None;

    for org in &customer.organizations {
        for proj in &org.projects {
            let ptype = match &proj.project_type {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            };
            if ptype == Some(2) {
                if let Some(team_cand) = try_collect_team_seat(
                    http,
                    site,
                    endpoints,
                    biz_api,
                    auth_header,
                    lang,
                    who,
                    &org.organization_id,
                    &org.organization_name,
                    &proj.project_id,
                    &proj.project_name,
                )
                .await
                {
                    out.push(team_cand);
                }
            } else if personal_org_proj.is_none() {
                personal_org_proj = Some((org.organization_id.clone(), proj.project_id.clone()));
            }
        }
    }

    if let Some((org_id, proj_id)) = personal_org_proj {
        let key = ensure_project_api_key(
            http,
            biz_api,
            auth_header,
            &org_id,
            &proj_id,
            "zcode-api-key",
            None,
            &[],
        )
        .await?;
        let sub_api = match site {
            ZhipuSite::BigModel => origin_of_url(&endpoints.bigmodel_coding_url),
            ZhipuSite::Zai => origin_of_url(&endpoints.zai_coding_url),
        };
        let sub_host = sub_api.as_deref().unwrap_or(biz_api);
        let has_plan = check_personal_coding_plan(http, sub_host, &key).await;
        let (base_url, plan_name, check_via) = match (site, has_plan) {
            (ZhipuSite::BigModel, true) => (
                endpoints.bigmodel_coding_url.clone(),
                "BigModel GLM Coding Plan",
                QuotaSource::Zhipu,
            ),
            (ZhipuSite::BigModel, false) => (
                endpoints.bigmodel_api_url.clone(),
                "BigModel 按量 API",
                QuotaSource::ZhipuBalance,
            ),
            (ZhipuSite::Zai, true) => (
                endpoints.zai_coding_url.clone(),
                "Z.ai GLM Coding Plan",
                QuotaSource::Zhipu,
            ),
            (ZhipuSite::Zai, false) => (
                endpoints.zai_api_url.clone(),
                "Z.ai 按量 API",
                QuotaSource::ZhipuBalance,
            ),
        };
        let mut extra_headers = BTreeMap::new();
        extra_headers.insert("X-Provider-Site".into(), site.api_provider_name().into());
        out.push(CandidateCredential {
            candidate_id: format!("personal:{}:{}", site.api_provider_name(), proj_id),
            label: who.to_string(),
            plan_name: plan_name.into(),
            base_url: base_url.clone(),
            is_coding_plan: has_plan,
            is_team_plan: false,
            selected_by_default: true,
            write: AuthorizedCredentialWrite {
                label: who.to_string(),
                api_key: key,
                base_url: Some(base_url.clone()),
                endpoint: Some("openai"),
                responses_api: None,
                model: None,
                auth_mode: None,
                quota: Some(QuotaConfig {
                    window_secs: 18000,
                    max_tokens: 0,
                    check_via: Some(check_via),
                }),
                extra_headers,
                oauth_secret: None,
                group_base_url_override: has_plan.then_some(base_url),
            },
        });
    }

    Ok(out)
}

#[allow(clippy::too_many_arguments)]
async fn try_collect_team_seat(
    http: &reqwest::Client,
    site: ZhipuSite,
    endpoints: &ZhipuEndpoints,
    biz_api: &str,
    auth_header: &str,
    lang: &str,
    who: &str,
    org_id: &str,
    org_name: &str,
    proj_id: &str,
    proj_name: &str,
) -> Option<CandidateCredential> {
    let hdrs = [
        ("Bigmodel-Organization", org_id),
        ("Bigmodel-Project", proj_id),
        ("Set-Language", lang),
    ];
    let sub_url = format!("{biz_api}/api/biz/team/subscribe/product/querySubscribeDetail");
    let detail = call_envelope(
        http,
        reqwest::Method::GET,
        &sub_url,
        Some(auth_header),
        None,
        &hdrs,
        None,
    )
    .await
    .ok()?;

    let status = detail
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let grant = detail
        .get("memberGrantStatus")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !status.eq_ignore_ascii_case("EFFECTIVE") || !grant.eq_ignore_ascii_case("VALID") {
        return None;
    }
    let key = ensure_project_api_key(
        http,
        biz_api,
        auth_header,
        org_id,
        proj_id,
        "zcode-team-api-key",
        Some(2),
        &hdrs,
    )
    .await
    .ok()?;
    let coding_url = match site {
        ZhipuSite::BigModel => endpoints.bigmodel_coding_url.clone(),
        ZhipuSite::Zai => endpoints.zai_coding_url.clone(),
    };
    let product_name = detail
        .get("productName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("GLM Coding Team");
    let team_suffix = if !proj_name.trim().is_empty() {
        proj_name.trim()
    } else if !org_name.trim().is_empty() {
        org_name.trim()
    } else {
        proj_id
    };
    let label = format!("{who} · {team_suffix}");
    let mut extra_headers = BTreeMap::new();
    extra_headers.insert("Bigmodel-Organization".into(), org_id.into());
    extra_headers.insert("Bigmodel-Project".into(), proj_id.into());

    Some(CandidateCredential {
        candidate_id: format!("team:{org_id}:{proj_id}"),
        label: label.clone(),
        plan_name: product_name.into(),
        base_url: coding_url.clone(),
        is_coding_plan: true,
        is_team_plan: true,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label,
            api_key: key,
            base_url: Some(coding_url.clone()),
            endpoint: Some("openai"),
            responses_api: None,
            model: None,
            auth_mode: None,
            quota: Some(QuotaConfig {
                window_secs: 18000,
                max_tokens: 0,
                check_via: Some(QuotaSource::Zhipu),
            }),
            extra_headers,
            oauth_secret: None,
            group_base_url_override: Some(coding_url),
        },
    })
}

fn format_user_label(user: Option<&CliPollUser>, site: ZhipuSite) -> String {
    if let Some(u) = user {
        let email = u.email.trim().trim_end_matches("@phone.local").trim();
        if !email.is_empty() {
            return email.to_string();
        }
        if !u.name.trim().is_empty() {
            return u.name.trim().to_string();
        }
        if !u.user_id.trim().is_empty() {
            return u.user_id.trim().to_string();
        }
    }
    match site {
        ZhipuSite::BigModel => "智谱账号".into(),
        ZhipuSite::Zai => "Z.ai 账号".into(),
    }
}

#[cfg(test)]
#[path = "zhipu_tests.rs"]
mod tests;
