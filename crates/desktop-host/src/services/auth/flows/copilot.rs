//! GitHub Copilot Device Flow 网页登录与会话交换流程。

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::pkce::short_sha256_hex;

const COPILOT_OAUTH_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

/// GitHub Copilot 上游端点配置（支持标准 `github.com` 与企业站点 `<name>.ghe.com`）。
#[derive(Debug, Clone)]
pub struct CopilotEndpoints {
    pub host: String,
    pub device_code_url: String,
    pub access_token_url: String,
    pub user_url: String,
    pub copilot_token_url: String,
    pub default_api_base: String,
    pub poll_floor_secs: u64,
}

impl Default for CopilotEndpoints {
    fn default() -> Self {
        Self::for_host(None)
    }
}

impl CopilotEndpoints {
    /// 按主机名构造 GitHub Copilot 授权端点；`None` 或空串表示 `github.com`。
    pub fn for_host(custom_host: Option<&str>) -> Self {
        let cleaned = custom_host
            .map(str::trim)
            .map(|h| {
                h.trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .trim_end_matches('/')
            })
            .filter(|h| !h.is_empty() && !h.eq_ignore_ascii_case("github.com"))
            // 严禁主机名包含路径/查询/userinfo/@ 等注入字符，防 Bearer token 泄漏至恶意域名。
            .filter(|h| {
                h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
                    && !h.starts_with('.')
                    && !h.ends_with('.')
                    && !h.contains("..")
            });

        match cleaned {
            None => Self {
                host: "github.com".into(),
                device_code_url: "https://github.com/login/device/code".into(),
                access_token_url: "https://github.com/login/oauth/access_token".into(),
                user_url: "https://api.github.com/user".into(),
                copilot_token_url: "https://api.github.com/copilot_internal/v2/token".into(),
                default_api_base: "https://api.githubcopilot.com".into(),
                poll_floor_secs: 5,
            },
            Some(ghe) => Self {
                host: ghe.to_ascii_lowercase(),
                device_code_url: format!("https://{ghe}/login/device/code"),
                access_token_url: format!("https://{ghe}/login/oauth/access_token"),
                user_url: format!("https://api.{ghe}/user"),
                copilot_token_url: format!("https://api.{ghe}/copilot_internal/v2/token"),
                default_api_base: format!("https://copilot-api.{ghe}"),
                poll_floor_secs: 5,
            },
        }
    }
}

#[derive(Deserialize)]
struct DeviceCodeReply {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default = "default_expires")]
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_expires() -> u64 {
    900
}

fn default_interval() -> u64 {
    5
}

#[derive(Deserialize)]
struct PollTokenReply {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: String,
}

#[derive(Deserialize)]
struct GitHubUserReply {
    #[serde(default)]
    login: String,
}

#[derive(Deserialize)]
struct CopilotTradeReply {
    token: String,
    #[serde(default)]
    endpoints: CopilotTradeEndpoints,
}

#[derive(Default, Deserialize)]
struct CopilotTradeEndpoints {
    #[serde(default)]
    api: String,
}

/// 启动并完成 GitHub Copilot Device Flow 授权。
pub async fn run_copilot_device_flow<F>(
    endpoints: &CopilotEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
) -> Result<CandidateCredential, String>
where
    F: FnMut(ProviderAuthStage),
{
    let http = crate::http_client::no_redirect_20s();

    let resp = http
        .post(&endpoints.device_code_url)
        .header("Accept", "application/json")
        .header("User-Agent", "ZhuYe-Desktop")
        .form(&[
            ("client_id", COPILOT_OAUTH_CLIENT_ID),
            ("scope", "read:user"),
        ])
        .send()
        .await
        .map_err(|e| format!("请求 GitHub Device Code 失败: {e}"))?;
    let status = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取 GitHub Device Code 响应失败: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "GitHub 拒绝发起设备登录 (HTTP {})",
            status.as_u16()
        ));
    }
    let dc: DeviceCodeReply =
        serde_json::from_slice(&bytes).map_err(|e| format!("解析设备码响应失败: {e}"))?;
    if dc.device_code.is_empty() || dc.user_code.is_empty() || dc.verification_uri.is_empty() {
        return Err("GitHub 未返回完整的 device_code / user_code".into());
    }

    on_stage(ProviderAuthStage::AwaitingDeviceCode {
        verification_uri: dc.verification_uri.clone(),
        user_code: dc.user_code.clone(),
        expires_in_secs: dc.expires_in,
    });

    let mut wait_secs = dc.interval.max(endpoints.poll_floor_secs);
    let gh_token = loop {
        if wait_secs > 0 {
            tokio::select! {
                _ = cancel.cancelled() => return Err("授权已取消".into()),
                _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
            }
        } else if cancel.is_cancelled() {
            return Err("授权已取消".into());
        }

        let poll_resp = http
            .post(&endpoints.access_token_url)
            .header("Accept", "application/json")
            .header("User-Agent", "ZhuYe-Desktop")
            .form(&[
                ("client_id", COPILOT_OAUTH_CLIENT_ID),
                ("device_code", dc.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await
            .map_err(|e| format!("轮询 GitHub 授权状态失败: {e}"))?;
        let poll_bytes = poll_resp
            .bytes()
            .await
            .map_err(|e| format!("读取 GitHub 授权响应失败: {e}"))?;
        let tok: PollTokenReply = serde_json::from_slice(&poll_bytes)
            .map_err(|e| format!("解析 GitHub 授权响应失败: {e}"))?;
        if !tok.access_token.is_empty() {
            break tok.access_token;
        }
        match tok.error.as_str() {
            "authorization_pending" | "" => continue,
            "slow_down" => {
                wait_secs = wait_secs.saturating_add(5);
            }
            "expired_token" => return Err("GitHub 设备授权码已过期，请重新发起".into()),
            "access_denied" => return Err("您在 GitHub 页面取消或拒绝了授权".into()),
            other => {
                let detail = if tok.error_description.is_empty() {
                    other.to_string()
                } else {
                    tok.error_description
                };
                return Err(format!("GitHub 授权失败: {detail}"));
            }
        }
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "GitHub 授权已通过，正在验证 Copilot 订阅会话…".into(),
    });

    let user_resp = http
        .get(&endpoints.user_url)
        .header("Authorization", format!("token {gh_token}"))
        .header("Accept", "application/json")
        .header("User-Agent", "ZhuYe-Desktop")
        .send()
        .await
        .map_err(|e| format!("获取 GitHub 用户信息失败: {e}"))?;
    let user_body = crate::http_client::read_bounded_bytes(
        user_resp,
        crate::http_client::DEFAULT_JSON_MAX_BYTES,
    )
    .await
    .unwrap_or_default();
    let user_info: GitHubUserReply =
        serde_json::from_slice(&user_body).unwrap_or(GitHubUserReply {
            login: String::new(),
        });
    let label = if !user_info.login.trim().is_empty() {
        user_info.login.trim().to_string()
    } else {
        "github-user".into()
    };

    let trade_resp = http
        .get(&endpoints.copilot_token_url)
        .header("Authorization", format!("token {gh_token}"))
        .header("Accept", "application/json")
        .header("Editor-Version", "vscode/1.140.0")
        .header("Editor-Plugin-Version", "copilot-chat/0.68.0")
        .header("Copilot-Integration-Id", "vscode-chat")
        .header("User-Agent", "GitHubCopilotChat/0.68.0")
        .send()
        .await
        .map_err(|e| format!("验证 GitHub Copilot 订阅会话失败: {e}"))?;
    let trade_status = trade_resp.status();
    let trade_body = crate::http_client::read_bounded_bytes(
        trade_resp,
        crate::http_client::DEFAULT_JSON_MAX_BYTES,
    )
    .await
    .unwrap_or_default();
    if !trade_status.is_success() {
        return Err(format!(
            "当前 GitHub 账号无法获取 Copilot 会话令牌 (HTTP {})：请确认已开通 Copilot 订阅并接受条款",
            trade_status.as_u16()
        ));
    }
    let traded: CopilotTradeReply = serde_json::from_slice(&trade_body)
        .map_err(|e| format!("解析 Copilot 会话响应失败: {e}"))?;
    if traded.token.trim().is_empty() {
        return Err("Copilot 返回了空会话令牌".into());
    }
    let api_base = if traded.endpoints.api.trim().is_empty() {
        endpoints.default_api_base.clone()
    } else {
        traded.endpoints.api
    };

    let secret_key = format!(
        "oauth/copilot/{}",
        short_sha256_hex(&format!("{}:{label}", endpoints.host))
    );
    let mut secret_endpoints = BTreeMap::new();
    secret_endpoints.insert("token_url".into(), endpoints.copilot_token_url.clone());
    secret_endpoints.insert("api_base".into(), api_base.clone());

    let payload = OAuthSecretPayload {
        kind: OAuthSecretKind::GitHubCopilot,
        access_token: gh_token,
        refresh_token: None,
        id_token: None,
        expires_at_unix: None,
        client_id: Some(COPILOT_OAUTH_CLIENT_ID.into()),
        host_id: Some(endpoints.host.clone()),
        account_id: Some(label.clone()),
        label: Some(label.clone()),
        plan: Some("GitHub Copilot".into()),
        scopes: vec!["read:user".into()],
        endpoints: secret_endpoints,
        extra: BTreeMap::new(),
    };

    Ok(CandidateCredential {
        candidate_id: secret_key.clone(),
        label: label.clone(),
        plan_name: "GitHub Copilot".into(),
        base_url: api_base.clone(),
        is_coding_plan: true,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label,
            api_key: format_secret_uri(&secret_key),
            base_url: Some(api_base),
            endpoint: Some("openai"),
            responses_api: Some(false),
            model: None,
            auth_mode: Some("oauth_copilot".into()),
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: Some((secret_key, payload)),
            group_base_url_override: None,
        },
    })
}
