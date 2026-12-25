//! Cursor 账号网页 PKCE 授权与用户信息采集流程。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::pkce::{decode_jwt_claims, generate_pkce_pair, short_sha256_hex};

const CONNECT_USER_AGENT: &str = "connect-es/1.6.1";
const CLIENT_VERSION: &str = "cli-2026.09.23-86fc751";
const FALLBACK_TTL_SECS: i64 = 30 * 24 * 3600;

/// 可注入测试 mock 地址的 Cursor 授权端点配置。
#[derive(Debug, Clone)]
pub struct CursorEndpoints {
    pub website: String,
    pub api_base: String,
    pub poll_floor_secs: u64,
}

impl Default for CursorEndpoints {
    fn default() -> Self {
        Self {
            website: "https://cursor.com".into(),
            api_base: "https://api2.cursor.sh".into(),
            poll_floor_secs: 2,
        }
    }
}

#[derive(Deserialize)]
struct AuthPollResp {
    #[serde(default, rename = "accessToken")]
    access_token: String,
    #[serde(default, rename = "refreshToken")]
    refresh_token: String,
}

/// 发起 Cursor PKCE 网页登录并拉取账号邮箱与订阅方案。
pub async fn run_cursor_flow<F>(
    endpoints: &CursorEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<CandidateCredential, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = crate::http_client::shared_20s();

    let (verifier, challenge) = generate_pkce_pair();
    let uuid = uuid::Uuid::new_v4().to_string();

    let mut auth_u = url::Url::parse(&format!(
        "{}/loginDeepControl",
        endpoints.website.trim_end_matches('/')
    ))
    .map_err(|e| format!("构造 Cursor 授权地址失败: {e}"))?;
    auth_u
        .query_pairs_mut()
        .append_pair("challenge", &challenge)
        .append_pair("uuid", &uuid)
        .append_pair("mode", "login")
        .append_pair("redirectTarget", "cli");

    on_stage(ProviderAuthStage::AwaitingBrowser {
        authorize_url: auth_u.to_string(),
        supports_pasted_callback: false,
        callback_port: None,
        pasted_hint: String::new(),
    });

    let api_base = endpoints.api_base.trim_end_matches('/');
    let poll_url = format!("{api_base}/auth/poll?uuid={uuid}&verifier={verifier}");
    let interval = Duration::from_secs(endpoints.poll_floor_secs);
    let mut consecutive_errs = 0u32;

    let tokens = loop {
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
            .header("Content-Type", "application/json")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                consecutive_errs += 1;
                if consecutive_errs >= 5 {
                    return Err(format!("轮询 Cursor 授权失败: {e}"));
                }
                continue;
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            consecutive_errs = 0;
            continue;
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err("Cursor 拒绝了本次登录授权 (HTTP 403)".into());
        }
        if !status.is_success() {
            consecutive_errs += 1;
            if consecutive_errs >= 5 {
                return Err(format!("Cursor 授权轮询返回异常 HTTP {}", status.as_u16()));
            }
            continue;
        }

        let parsed: AuthPollResp = resp
            .json()
            .await
            .map_err(|e| format!("解析 Cursor 授权响应失败: {e}"))?;
        if parsed.access_token.trim().is_empty() {
            return Err("Cursor 登录完成但未返回 accessToken".into());
        }
        break parsed;
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "授权成功，正在获取 Cursor 账号与订阅信息…".into(),
    });

    let (email, plan) = fetch_whoami(&http, api_base, &tokens.access_token).await;
    let claims = decode_jwt_claims(&tokens.access_token);
    let exp_unix = claims
        .as_ref()
        .and_then(|c| c.get("exp").and_then(Value::as_i64))
        .unwrap_or_else(|| chrono::Utc::now().timestamp() + FALLBACK_TTL_SECS);
    let sub = claims
        .as_ref()
        .and_then(|c| c.get("sub").and_then(Value::as_str))
        .map(str::to_string);

    let label = if !email.is_empty() {
        email.clone()
    } else if let Some(ref s) = sub {
        format!("Cursor · {s}")
    } else {
        "Cursor 账号".into()
    };

    let fp = short_sha256_hex(if !email.is_empty() {
        &email
    } else {
        &tokens.access_token
    });
    let secret_key = format!("oauth/cursor/{fp}");
    let secret_uri = format_secret_uri(&secret_key);

    let mut store_endpoints = BTreeMap::new();
    store_endpoints.insert("api_base".into(), api_base.to_string());

    let payload = OAuthSecretPayload {
        kind: OAuthSecretKind::Cursor,
        access_token: tokens.access_token,
        refresh_token: (!tokens.refresh_token.trim().is_empty()).then_some(tokens.refresh_token),
        id_token: None,
        expires_at_unix: Some(exp_unix),
        client_id: None,
        host_id: None,
        account_id: sub.or_else(|| (!email.is_empty()).then_some(email)),
        label: Some(label.clone()),
        plan: (!plan.is_empty()).then(|| plan.clone()),
        scopes: vec![],
        endpoints: store_endpoints,
        extra: BTreeMap::new(),
    };

    Ok(CandidateCredential {
        candidate_id: "cursor-default".into(),
        label: label.clone(),
        plan_name: if plan.is_empty() {
            "Cursor".into()
        } else {
            plan
        },
        base_url: api_base.to_string(),
        is_coding_plan: false,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label,
            api_key: secret_uri,
            base_url: Some(api_base.to_string()),
            endpoint: Some("cursor"),
            responses_api: Some(false),
            model: None,
            auth_mode: Some("oauth_cursor".into()),
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: Some((secret_key, payload)),
            group_base_url_override: Some(api_base.to_string()),
        },
    })
}

async fn fetch_whoami(http: &reqwest::Client, api_base: &str, token: &str) -> (String, String) {
    let me_req = unary_json(http, api_base, "aiserver.v1.DashboardService/GetMe", token);
    let plan_req = unary_json(
        http,
        api_base,
        "aiserver.v1.DashboardService/GetPlanInfo",
        token,
    );
    let (me_res, plan_res) = tokio::join!(me_req, plan_req);
    let email = me_res
        .as_ref()
        .and_then(|v| v.get("email").and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let plan = plan_res
        .as_ref()
        .and_then(|v| {
            v.get("planInfo")
                .and_then(|p| p.get("planName"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    (email, plan)
}

async fn unary_json(
    http: &reqwest::Client,
    api_base: &str,
    method: &str,
    token: &str,
) -> Option<Value> {
    let url = format!("{}/{method}", api_base.trim_end_matches('/'));
    let resp = http
        .post(url)
        .header("Content-Type", "application/json")
        .header("Connect-Protocol-Version", "1")
        .header("User-Agent", CONNECT_USER_AGENT)
        .header("Authorization", format!("Bearer {token}"))
        .header("x-cursor-client-version", CLIENT_VERSION)
        .header("x-cursor-client-type", "cli")
        .header("x-ghost-mode", "true")
        .body("{}")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes =
        crate::http_client::read_bounded_bytes(resp, crate::http_client::DEFAULT_JSON_MAX_BYTES)
            .await
            .ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
#[path = "cursor_tests.rs"]
mod tests;
