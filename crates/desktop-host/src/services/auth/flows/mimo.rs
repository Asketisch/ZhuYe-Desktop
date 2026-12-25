//! 小米 MiMo 账号长轮询扫码/网页登录与自动会话交换（含 Token Plan 自动探测）。

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::flows::mimo_session::{
    MIMO_USER_AGENT as USER_AGENT, establish_mimo_session, probe_service_sid, probe_token_plan,
};
use crate::services::auth::pkce::{random_hex, short_sha256_hex};

const SESSION_TTL_SECS: i64 = 24 * 3600;

/// 可注入测试 mock 地址的小米 MiMo 端点配置。
#[derive(Debug, Clone)]
pub struct MimoEndpoints {
    pub account_base: String,
    pub sgp_base: String,
    pub ru_base: String,
    pub in_base: String,
    pub platform_base: String,
    pub poll_interval_secs: u64,
}

impl Default for MimoEndpoints {
    fn default() -> Self {
        Self {
            account_base: "https://account.xiaomi.com".into(),
            sgp_base: "https://mimo-server-sgp.xiaomimimo.com/api".into(),
            ru_base: "https://mimo-server-ru.xiaomimimo.com/api".into(),
            in_base: "https://mimo-server-in.xiaomimimo.com/api".into(),
            platform_base: "https://platform.xiaomimimo.com".into(),
            poll_interval_secs: 1,
        }
    }
}

impl MimoEndpoints {
    fn base_for_region(&self, region: &str) -> &str {
        match region.trim().to_ascii_uppercase().as_str() {
            "RU" => &self.ru_base,
            "IN" => &self.in_base,
            _ => &self.sgp_base,
        }
    }
}

fn parse_xiaomi_guard_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim().trim_start_matches("&&&START&&&");
    serde_json::from_str(trimmed).ok()
}

/// 执行小米账号长轮询网页登录并探测 MiMo App 会话与开放平台 Token Plan。
pub async fn run_mimo_flow<F>(
    endpoints: &MimoEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<Vec<CandidateCredential>, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(65))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("构造 MiMo HTTP 客户端失败: {e}"))?;

    let device_id = format!("pc_{}", random_hex(16));
    let account_base = endpoints.account_base.trim_end_matches('/');
    let default_base = endpoints.sgp_base.trim_end_matches('/');
    let (sid, callback) = probe_service_sid(&http, default_base).await;

    let mut login_q = url::Url::parse(&format!("{account_base}/longPolling/loginUrl"))
        .map_err(|e| format!("构造小米登录轮询 URL 失败: {e}"))?;
    let qs_encoded: String = url::form_urlencoded::byte_serialize(sid.as_bytes()).collect();
    login_q
        .query_pairs_mut()
        .append_pair("_group", "DEFAULT")
        .append_pair("_qrsize", "240")
        .append_pair("qs", &format!("%3Fsid%3D{qs_encoded}%26_json%3Dtrue"))
        .append_pair("callback", &callback)
        .append_pair("_hasLogo", "false")
        .append_pair("sid", &sid)
        .append_pair("serviceParam", "")
        .append_pair("_locale", "zh_CN");

    let lp_resp = http
        .get(login_q)
        .header("User-Agent", USER_AGENT)
        .header(
            "Cookie",
            format!("deviceId={device_id}; pass_ua=pc; uLocale=zh_CN"),
        )
        .send()
        .await
        .map_err(|e| format!("获取小米登录页失败: {e}"))?;
    let lp_status = lp_resp.status();
    let lp_text =
        crate::http_client::read_bounded_text(lp_resp, crate::http_client::DEFAULT_JSON_MAX_BYTES)
            .await
            .unwrap_or_default();
    let lp_json = parse_xiaomi_guard_json(&lp_text).ok_or_else(|| {
        format!(
            "小米登录入口返回格式异常 (HTTP {}): {}",
            lp_status.as_u16(),
            lp_text
        )
    })?;
    let code = lp_json.get("code").and_then(Value::as_i64).unwrap_or(-1);
    let login_url = lp_json
        .get("loginUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let lp_url = lp_json
        .get("lp")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if code != 0 || login_url.is_empty() || lp_url.is_empty() {
        let desc = lp_json.get("desc").and_then(Value::as_str).unwrap_or("");
        return Err(format!(
            "小米登录服务拒绝初始化 (HTTP {}): {desc}",
            lp_status.as_u16()
        ));
    }

    on_stage(ProviderAuthStage::AwaitingBrowser {
        authorize_url: login_url,
        supports_pasted_callback: false,
        callback_port: None,
        pasted_hint: String::new(),
    });

    let wait_interval = Duration::from_secs(endpoints.poll_interval_secs);
    let mut consecutive_errs = 0u32;
    let ticket = loop {
        if cancel.is_cancelled() {
            return Err("授权已取消".into());
        }
        let resp = http
            .get(&lp_url)
            .header("User-Agent", USER_AGENT)
            .header(
                "Cookie",
                format!("deviceId={device_id}; pass_ua=pc; uLocale=zh_CN"),
            )
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                consecutive_errs = 0;
                let text = crate::http_client::read_bounded_text(
                    r,
                    crate::http_client::DEFAULT_JSON_MAX_BYTES,
                )
                .await
                .unwrap_or_default();
                if let Some(v) = parse_xiaomi_guard_json(&text) {
                    let pt = v
                        .get("passToken")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let uid = v
                        .get("userId")
                        .and_then(|u| {
                            u.as_str()
                                .map(str::to_string)
                                .or_else(|| u.as_i64().map(|n| n.to_string()))
                        })
                        .unwrap_or_default();
                    if !pt.is_empty() && !uid.is_empty() {
                        let cuid = v
                            .get("cUserId")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        break (uid, cuid, pt.to_string());
                    }
                }
            }
            Ok(_) | Err(_) => {
                consecutive_errs += 1;
                if consecutive_errs >= 20 {
                    return Err("小米长轮询登录连续超时失败，请重试".into());
                }
            }
        }
        if !wait_interval.is_zero() {
            tokio::select! {
                _ = cancel.cancelled() => return Err("授权已取消".into()),
                _ = tokio::time::sleep(wait_interval) => {}
            }
        }
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "小米账号登录成功，正在建立 MiMo 会话与探测 Token Plan…".into(),
    });

    let (user_id, c_user_id, pass_token) = ticket;
    let mut active_base = default_base.to_string();
    let mut session_res = establish_mimo_session(
        &http,
        &active_base,
        &user_id,
        &c_user_id,
        &pass_token,
        &device_id,
    )
    .await?;

    if let Some(region) = session_res
        .1
        .get("region")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        let target_base = endpoints.base_for_region(region).trim_end_matches('/');
        if target_base != active_base
            && let Ok(switched) = establish_mimo_session(
                &http,
                target_base,
                &user_id,
                &c_user_id,
                &pass_token,
                &device_id,
            )
            .await
        {
            active_base = target_base.to_string();
            session_res = switched;
        }
    }

    let (cookie_header, me) = session_res;
    let eff_uid = me
        .get("userId")
        .and_then(|u| {
            u.as_str()
                .map(str::to_string)
                .or_else(|| u.as_i64().map(|n| n.to_string()))
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| user_id.clone());

    let route_base = format!("{}/route", active_base.trim_end_matches('/'));
    let fp = short_sha256_hex(&eff_uid);
    let secret_key = format!("oauth/mimo/{fp}");
    let secret_uri = format_secret_uri(&secret_key);

    let creds_json = json!({
        "userId": eff_uid,
        "cUserId": c_user_id,
        "passToken": pass_token,
        "deviceId": device_id,
        "base": active_base,
    })
    .to_string();

    let mut store_endpoints = BTreeMap::new();
    store_endpoints.insert("api_base".into(), route_base.clone());
    store_endpoints.insert("login_base".into(), active_base);

    let payload = OAuthSecretPayload {
        kind: OAuthSecretKind::XiaomiMimo,
        access_token: cookie_header,
        refresh_token: Some(creds_json),
        id_token: None,
        expires_at_unix: Some(chrono::Utc::now().timestamp() + SESSION_TTL_SECS),
        client_id: None,
        host_id: Some(fp.clone()),
        account_id: Some(eff_uid.clone()),
        label: Some(format!("MiMo · {eff_uid}")),
        plan: Some("MiMo App".into()),
        scopes: vec![],
        endpoints: store_endpoints,
        extra: BTreeMap::new(),
    };

    let mut candidates = vec![CandidateCredential {
        candidate_id: "mimo-app".into(),
        label: format!("MiMo · {eff_uid}"),
        plan_name: "小米 MiMo App 会话".into(),
        base_url: route_base.clone(),
        is_coding_plan: false,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label: format!("MiMo · {eff_uid}"),
            api_key: secret_uri,
            base_url: Some(route_base.clone()),
            endpoint: Some("openai"),
            responses_api: Some(false),
            model: Some("mimo-v2-pro".into()),
            auth_mode: Some("oauth_mimo".into()),
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: Some((secret_key, payload)),
            group_base_url_override: Some(route_base),
        },
    }];

    if let Some((tp_key, tp_base, plan_name)) = probe_token_plan(
        &http,
        endpoints.platform_base.trim_end_matches('/'),
        &user_id,
        &c_user_id,
        &pass_token,
        &device_id,
    )
    .await
    {
        let label = format!("MiMo Token Plan · {eff_uid}");
        candidates.push(CandidateCredential {
            candidate_id: "mimo-token-plan".into(),
            label: label.clone(),
            plan_name,
            base_url: tp_base.clone(),
            is_coding_plan: true,
            is_team_plan: false,
            selected_by_default: true,
            write: AuthorizedCredentialWrite {
                label,
                api_key: tp_key,
                base_url: Some(tp_base.clone()),
                endpoint: Some("openai"),
                responses_api: Some(false),
                model: None,
                auth_mode: None,
                quota: None,
                extra_headers: BTreeMap::new(),
                oauth_secret: None,
                group_base_url_override: Some(tp_base),
            },
        });
    }

    Ok(candidates)
}

#[cfg(test)]
#[path = "mimo_tests.rs"]
mod tests;
