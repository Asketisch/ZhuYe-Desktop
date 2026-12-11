//! OpenAI ChatGPT OAuth（公开动态客户端 + PKCE + 回环回调）授权流程。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::loopback::LoopbackCallbackServer;
use crate::services::auth::pkce::{
    decode_jwt_claims, ensure_persisted_uuid, generate_pkce_pair, random_token, short_sha256_hex,
};

const HOST_ID_FILE: &str = "openai-oauth-host-id";
const DYNAMIC_CLIENT_ID: &str = "dynamic_agent_client";
const AGENT_NAME_HINT: &str = "zhuye";
const DIRECT_SCOPE: &str = "chatgpt.tokens.use.direct";
const OAUTH_SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const RESOURCE_URI: &str = "https://api.openai.com/v1";

/// OpenAI ChatGPT OAuth 上游端点配置（测试可覆写）。
#[derive(Debug, Clone)]
pub struct OpenAIOAuthEndpoints {
    pub issuer: String,
    pub authorize_url: String,
    pub token_url: String,
    pub api_base: String,
    pub preferred_ports: Vec<u16>,
}

impl Default for OpenAIOAuthEndpoints {
    fn default() -> Self {
        Self {
            issuer: "https://auth.openai.com".into(),
            authorize_url: "https://auth.openai.com/api/accounts/authorize".into(),
            token_url: "https://auth.openai.com/api/accounts/oauth/token".into(),
            api_base: "https://api.openai.com".into(),
            preferred_ports: vec![1455],
        }
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    id_token: String,
    #[serde(default)]
    expires_in: f64,
    #[serde(default)]
    scope: String,
}

/// 启动并执行 OpenAI ChatGPT OAuth 授权流程。
pub async fn run_openai_oauth_flow<F, L>(
    endpoints: &OpenAIOAuthEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
    mut on_loopback: L,
) -> Result<CandidateCredential, String>
where
    F: FnMut(ProviderAuthStage),
    L: FnMut(Arc<LoopbackCallbackServer>),
{
    let host_id = ensure_persisted_uuid(HOST_ID_FILE, true);
    let (verifier, challenge) = generate_pkce_pair();
    let state = random_token(24);
    let nonce = random_token(24);

    let (server, rx) = LoopbackCallbackServer::start(
        &endpoints.preferred_ports,
        "/auth/callback",
        Some(state.clone()),
    )
    .await
    .map_err(|e| e.msg)?;
    let redirect_uri = server.redirect_uri().to_string();
    let port = server.callback_port();
    let server = Arc::new(server);
    on_loopback(server.clone());

    let mut auth_url = url::Url::parse(&endpoints.authorize_url)
        .map_err(|e| format!("无效的 OpenAI 授权地址: {e}"))?;
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", DYNAMIC_CLIENT_ID)
        .append_pair("agent_name_hint", AGENT_NAME_HINT)
        .append_pair("ext_agent_host_id", &host_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("resource", RESOURCE_URI)
        .append_pair("scope", OAUTH_SCOPES)
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");

    on_stage(ProviderAuthStage::AwaitingBrowser {
        authorize_url: auth_url.to_string(),
        supports_pasted_callback: true,
        callback_port: port,
        pasted_hint: "若浏览器未自动跳回应用，可复制地址栏中的 http://127.0.0.1:... 回调网址粘贴到此处完成授权。".into(),
    });

    let callback = tokio::select! {
        _ = cancel.cancelled() => {
            server.shutdown();
            return Err("授权已取消".into());
        }
        res = rx => {
            match res {
                Ok(Ok(cb)) => cb,
                Ok(Err(err)) => return Err(err),
                Err(_) => return Err("回调通道已关闭，请重新发起授权".into()),
            }
        }
    };

    on_stage(ProviderAuthStage::Exchanging {
        detail: "已收到授权回调，正在交换并校验 ChatGPT OAuth 令牌…".into(),
    });

    let client_id = callback
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "OpenAI 未在回调中返回动态注册 client_id，请重试".to_string())?
        .to_string();

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))?;

    let resp = http
        .post(&endpoints.token_url)
        .header("Accept", "application/json")
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", client_id.as_str()),
            ("code", callback.code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("resource", RESOURCE_URI),
        ])
        .send()
        .await
        .map_err(|e| format!("请求 OpenAI Token 端点失败: {e}"))?;

    let status = resp.status();
    let body_bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取 OpenAI Token 响应失败: {e}"))?;
    if !status.is_success() {
        let preview = String::from_utf8_lossy(&body_bytes);
        return Err(format!(
            "OpenAI 令牌交换被拒绝 (HTTP {}): {preview}",
            status.as_u16()
        ));
    }
    let tok: TokenReply =
        serde_json::from_slice(&body_bytes).map_err(|e| format!("解析令牌响应失败: {e}"))?;
    if tok.access_token.is_empty() || tok.refresh_token.is_empty() || tok.id_token.is_empty() {
        return Err("OpenAI 未返回完整的访问/刷新/身份令牌".into());
    }
    let scopes: Vec<String> = tok.scope.split_whitespace().map(str::to_string).collect();
    if !scopes.iter().any(|s| s == DIRECT_SCOPE) {
        return Err(format!(
            "OpenAI 未授予直连作用域 ({DIRECT_SCOPE})，当前 ChatGPT 账号可能不支持订阅 API 直连"
        ));
    }

    let claims = decode_jwt_claims(&tok.id_token)
        .ok_or_else(|| "无法解析 OpenAI id_token 声明".to_string())?;
    let iss = claims
        .get("iss")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim_end_matches('/');
    if iss != endpoints.issuer.trim_end_matches('/') {
        return Err(format!("id_token 签发方不匹配: {iss}"));
    }
    let id_nonce = claims
        .get("nonce")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    if id_nonce != nonce {
        return Err("id_token nonce 校验失败".into());
    }

    let sub = claims
        .get("sub")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let email = claims
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let plan = claims
        .get("https://api.openai.com/auth")
        .and_then(|a| a.get("chatgpt_plan_type"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let label = if !email.trim().is_empty() {
        email.trim().to_string()
    } else if !sub.trim().is_empty() {
        sub.clone()
    } else {
        "ChatGPT Account".to_string()
    };

    let secret_key = format!(
        "oauth/openai/{}",
        short_sha256_hex(&format!("{sub}:{label}"))
    );
    let mut secret_endpoints = BTreeMap::new();
    secret_endpoints.insert("token_url".into(), endpoints.token_url.clone());
    secret_endpoints.insert("api_base".into(), endpoints.api_base.clone());
    let expires_at = if tok.expires_in > 0.0 {
        Some(chrono::Utc::now().timestamp() + tok.expires_in as i64)
    } else {
        None
    };

    let payload = OAuthSecretPayload {
        kind: OAuthSecretKind::OpenAIChatGpt,
        access_token: tok.access_token,
        refresh_token: Some(tok.refresh_token),
        id_token: Some(tok.id_token),
        expires_at_unix: expires_at,
        client_id: Some(client_id),
        host_id: Some(host_id),
        account_id: (!sub.is_empty()).then_some(sub),
        label: Some(label.clone()),
        plan: plan.clone(),
        scopes,
        endpoints: secret_endpoints,
        extra: BTreeMap::new(),
    };

    let plan_label = plan
        .map(|p| format!("ChatGPT {p}"))
        .unwrap_or_else(|| "ChatGPT OAuth".into());

    Ok(CandidateCredential {
        candidate_id: secret_key.clone(),
        label: label.clone(),
        plan_name: plan_label,
        base_url: endpoints.api_base.clone(),
        is_coding_plan: true,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label,
            api_key: format_secret_uri(&secret_key),
            base_url: Some(endpoints.api_base.clone()),
            endpoint: Some("openai"),
            responses_api: Some(true),
            model: None,
            auth_mode: Some("oauth_openai".into()),
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: Some((secret_key, payload)),
            group_base_url_override: None,
        },
    })
}
