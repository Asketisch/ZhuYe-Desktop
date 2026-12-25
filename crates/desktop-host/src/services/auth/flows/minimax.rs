//! MiniMax Code（国内版 / 海外版）OAuth 2.0 Device Flow + PKCE 登录授权流程。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zhuye_config::QuotaConfig;
use zhuye_llm::QuotaSource;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::catalog::MiniMaxSite;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::pkce::{decode_jwt_claims, generate_pkce_pair, short_sha256_hex};

const CLIENT_ID: &str = "mcode-public";
const SCOPE: &str = "agent.default";
const AUDIENCE: &str = "agent-backend";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// 可注入测试 mock 地址的 MiniMax Code 端点配置。
#[derive(Debug, Clone)]
pub struct MiniMaxEndpoints {
    pub cn_account: String,
    pub cn_llm: String,
    pub global_account: String,
    pub global_llm: String,
    pub poll_floor_secs: u64,
}

impl Default for MiniMaxEndpoints {
    fn default() -> Self {
        Self {
            cn_account: "https://account.minimax.cn".into(),
            cn_llm: "https://agent.minimax.cn/mavis/api/v1/llm/v1".into(),
            global_account: "https://account.minimax.io".into(),
            global_llm: "https://agent.minimax.io/mavis/api/v1/llm/v1".into(),
            poll_floor_secs: 3,
        }
    }
}

impl MiniMaxEndpoints {
    fn urls(&self, site: MiniMaxSite) -> (&str, &str, &str) {
        match site {
            MiniMaxSite::Cn => (&self.cn_account, &self.cn_llm, "cn"),
            MiniMaxSite::Global => (&self.global_account, &self.global_llm, "global"),
        }
    }
}

#[derive(Deserialize)]
struct DeviceCodeResp {
    #[serde(default)]
    user_code: String,
    #[serde(default)]
    device_code: String,
    #[serde(default)]
    verification_uri: String,
    #[serde(default)]
    verification_url: String,
    #[serde(default)]
    verification_uri_complete: String,
    #[serde(default)]
    expires_in: f64,
    #[serde(default)]
    expired_in: f64,
    #[serde(default)]
    interval: f64,
}

#[derive(Deserialize)]
struct TokenPollResp {
    #[serde(default)]
    error: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: f64,
}

/// 发起 MiniMax Code Device Flow + PKCE 授权，返回写入加密库的新凭据候选项。
pub async fn run_minimax_device_flow<F>(
    site: MiniMaxSite,
    endpoints: &MiniMaxEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<CandidateCredential, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("构造 MiniMax HTTP 客户端失败: {e}"))?;

    let (account_base, llm_base, site_slug) = endpoints.urls(site);
    let account_base = account_base.trim_end_matches('/');
    let llm_base = llm_base.trim_end_matches('/');

    let (verifier, challenge) = generate_pkce_pair();
    let device_url = format!("{account_base}/oauth2/device/code");
    let dev_resp = post_form_no_cross_redirect(
        &http,
        &device_url,
        &[
            ("client_id", CLIENT_ID),
            ("scope", SCOPE),
            ("audience", AUDIENCE),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ],
    )
    .await?;

    let dev: DeviceCodeResp = serde_json::from_slice(&dev_resp)
        .map_err(|e| format!("解析 MiniMax 设备码响应失败: {e}"))?;
    let user_code = dev.user_code.trim().to_string();
    let device_code = dev.device_code.trim().to_string();
    let uri = if !dev.verification_uri_complete.trim().is_empty() {
        dev.verification_uri_complete.trim().to_string()
    } else if !dev.verification_uri.trim().is_empty() {
        dev.verification_uri.trim().to_string()
    } else {
        dev.verification_url.trim().to_string()
    };
    if user_code.is_empty() || uri.is_empty() || (device_code.is_empty() && dev.expired_in <= 0.0) {
        return Err("MiniMax 设备授权接口未返回完整的用户授权码或验证链接".into());
    }

    let by_user_code = device_code.is_empty();
    let expires_in_secs = if dev.expires_in > 0.0 {
        dev.expires_in as u64
    } else if dev.expired_in > 0.0 {
        if dev.expired_in < 1e12 {
            dev.expired_in as u64
        } else {
            let now_ms = chrono::Utc::now().timestamp_millis() as f64;
            ((dev.expired_in - now_ms) / 1000.0).max(60.0) as u64
        }
    } else {
        600
    };

    let raw_interval_secs = if by_user_code && dev.interval >= 1000.0 {
        (dev.interval / 1000.0) as u64
    } else if dev.interval > 0.0 {
        dev.interval as u64
    } else {
        5
    };
    let mut interval = Duration::from_secs(raw_interval_secs.max(endpoints.poll_floor_secs));

    on_stage(ProviderAuthStage::AwaitingDeviceCode {
        verification_uri: uri,
        user_code: user_code.clone(),
        expires_in_secs,
    });

    let token_url = format!("{account_base}/oauth2/token");
    let poll_key = if by_user_code {
        ("user_code", user_code.as_str())
    } else {
        ("device_code", device_code.as_str())
    };
    let mut failures = 0u32;

    let tok = loop {
        if !interval.is_zero() {
            tokio::select! {
                _ = cancel.cancelled() => return Err("授权已取消".into()),
                _ = tokio::time::sleep(interval) => {}
            }
        } else if cancel.is_cancelled() {
            return Err("授权已取消".into());
        }

        let resp = http
            .post(&token_url)
            .header("Accept", "application/json")
            .form(&[
                ("grant_type", DEVICE_GRANT),
                poll_key,
                ("client_id", CLIENT_ID),
                ("code_verifier", verifier.as_str()),
            ])
            .send()
            .await;

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                failures += 1;
                if failures > 3 {
                    return Err(format!("轮询 MiniMax 授权失败: {e}"));
                }
                continue;
            }
        };
        if resp.status().is_redirection() {
            return Err("MiniMax 登录发生跨区重定向（请确认当前站区或网络出口）".into());
        }
        let status = resp.status();
        let bytes = crate::http_client::read_bounded_bytes(
            resp,
            crate::http_client::DEFAULT_JSON_MAX_BYTES,
        )
        .await
        .unwrap_or_default();
        let Ok(parsed) = serde_json::from_slice::<TokenPollResp>(&bytes) else {
            failures += 1;
            if failures > 3 {
                return Err(format!(
                    "MiniMax 令牌轮询返回非 JSON (HTTP {})",
                    status.as_u16()
                ));
            }
            continue;
        };

        let status_lc = parsed.status.to_ascii_lowercase();
        if parsed.error == "authorization_pending"
            || (status.is_success() && status_lc == "pending")
        {
            failures = 0;
            continue;
        }
        if parsed.error == "slow_down" || (status.is_success() && status_lc == "slow_down") {
            failures = 0;
            interval += Duration::from_secs(5);
            continue;
        }
        if parsed.error == "access_denied" || status_lc == "denied" || status_lc == "access_denied"
        {
            return Err("网页端已拒绝本次 MiniMax 登录授权".into());
        }
        if parsed.error == "expired_token" || status_lc == "expired" || status_lc == "expired_token"
        {
            return Err("MiniMax 设备授权码已过期，请重新发起".into());
        }
        if !status.is_success() || !parsed.error.is_empty() {
            let code = status.as_u16();
            if (code == 408 || code == 429 || code >= 500) && failures < 3 {
                failures += 1;
                continue;
            }
            return Err(format!(
                "MiniMax 授权失败: {} (HTTP {code})",
                if parsed.error.is_empty() {
                    "oauth_error"
                } else {
                    &parsed.error
                }
            ));
        }
        if parsed.access_token.trim().is_empty() {
            return Err("MiniMax 授权服务未返回 access_token".into());
        }
        break parsed;
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "授权成功，正在加密保存 MiniMax Code 凭据…".into(),
    });

    let claims = decode_jwt_claims(&tok.access_token);
    let subject = claims
        .as_ref()
        .and_then(|c| c.get("sub").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let account_id = claims
        .as_ref()
        .and_then(|c| c.get("account_id").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| subject.clone());

    let display_label = match (&account_id, site) {
        (Some(id), MiniMaxSite::Cn) => format!("MiniMax 国内 · {id}"),
        (Some(id), MiniMaxSite::Global) => format!("MiniMax Global · {id}"),
        (None, MiniMaxSite::Cn) => "MiniMax Code (国内)".into(),
        (None, MiniMaxSite::Global) => "MiniMax Code (Global)".into(),
    };

    let fp = short_sha256_hex(account_id.as_deref().unwrap_or(&tok.access_token));
    let secret_entry_key = format!("oauth/minimax/{site_slug}/{fp}");
    let secret_uri = format_secret_uri(&secret_entry_key);

    let mut store_endpoints = BTreeMap::new();
    store_endpoints.insert("token_url".into(), token_url);
    store_endpoints.insert("api_base".into(), llm_base.to_string());

    let expires_at_unix = if tok.expires_in > 0.0 {
        Some(chrono::Utc::now().timestamp() + tok.expires_in as i64)
    } else {
        None
    };

    let payload = OAuthSecretPayload {
        kind: OAuthSecretKind::MiniMaxCode,
        access_token: tok.access_token,
        refresh_token: (!tok.refresh_token.trim().is_empty()).then_some(tok.refresh_token),
        id_token: None,
        expires_at_unix,
        client_id: Some(CLIENT_ID.into()),
        host_id: Some(site_slug.into()),
        account_id,
        label: Some(display_label.clone()),
        plan: Some("MiniMax Code".into()),
        scopes: vec![SCOPE.into()],
        endpoints: store_endpoints,
        extra: BTreeMap::new(),
    };

    Ok(CandidateCredential {
        candidate_id: format!("minimax-{site_slug}"),
        label: display_label.clone(),
        plan_name: "MiniMax Code / M Plan".into(),
        base_url: llm_base.to_string(),
        is_coding_plan: true,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label: display_label,
            api_key: secret_uri,
            base_url: Some(llm_base.to_string()),
            endpoint: Some("anthropic"),
            responses_api: Some(false),
            model: None,
            auth_mode: Some("oauth_minimax".into()),
            quota: Some(QuotaConfig {
                window_secs: 18000,
                max_tokens: 0,
                check_via: Some(QuotaSource::Minimax),
            }),
            extra_headers: BTreeMap::new(),
            oauth_secret: Some((secret_entry_key, payload)),
            group_base_url_override: Some(llm_base.to_string()),
        },
    })
}

async fn post_form_no_cross_redirect(
    http: &reqwest::Client,
    url: &str,
    form: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let resp = http
        .post(url)
        .header("Accept", "application/json")
        .form(form)
        .send()
        .await
        .map_err(|e| format!("请求 MiniMax 设备码服务失败: {e}"))?;
    if resp.status().is_redirection() {
        return Err("MiniMax 服务发生跨区跳转，请确认国内/海外站区或代理网络设置".into());
    }
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取 MiniMax 设备码响应失败: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "MiniMax 发起设备授权失败 (HTTP {}): {}",
            status.as_u16(),
            String::from_utf8_lossy(&bytes)
                .chars()
                .take(200)
                .collect::<String>()
        ));
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
#[path = "minimax_tests.rs"]
mod tests;
