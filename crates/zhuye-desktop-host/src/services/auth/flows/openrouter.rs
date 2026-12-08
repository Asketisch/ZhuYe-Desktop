//! OpenRouter 标准 OAuth PKCE 浏览器授权（直接换回持久 API Key）。

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use zhuye_config::QuotaConfig;
use zhuye_llm::QuotaSource;

use crate::services::auth::ProviderAuthStage;
use crate::services::auth::commit::AuthorizedCredentialWrite;
use crate::services::auth::flows::CandidateCredential;
use crate::services::auth::loopback::LoopbackCallbackServer;
use crate::services::auth::pkce::{generate_pkce_pair, short_sha256_hex};

/// OpenRouter OAuth PKCE 上游端点配置（测试可覆写）。
#[derive(Debug, Clone)]
pub struct OpenRouterEndpoints {
    pub auth_url: String,
    pub exchange_url: String,
    pub key_info_url: String,
    pub default_base_url: String,
}

impl Default for OpenRouterEndpoints {
    fn default() -> Self {
        Self {
            auth_url: "https://openrouter.ai/auth".into(),
            exchange_url: "https://openrouter.ai/api/v1/auth/keys".into(),
            key_info_url: "https://openrouter.ai/api/v1/auth/key".into(),
            default_base_url: "https://openrouter.ai/api/v1".into(),
        }
    }
}

#[derive(Deserialize)]
struct ExchangeReply {
    key: String,
}

#[derive(Deserialize)]
struct KeyInfoReply {
    #[serde(default)]
    data: KeyInfoData,
}

#[derive(Default, Deserialize)]
struct KeyInfoData {
    #[serde(default)]
    label: String,
}

/// 启动并执行 OpenRouter OAuth PKCE 流程。
pub async fn run_openrouter_pkce_flow<F, L>(
    endpoints: &OpenRouterEndpoints,
    cancel: &CancellationToken,
    mut on_stage: F,
    mut on_loopback: L,
) -> Result<CandidateCredential, String>
where
    F: FnMut(ProviderAuthStage),
    L: FnMut(Arc<LoopbackCallbackServer>),
{
    let (verifier, challenge) = generate_pkce_pair();
    let (server, rx) = LoopbackCallbackServer::start(&[], "/callback", None)
        .await
        .map_err(|e| e.msg)?;
    let redirect_uri = server.redirect_uri().to_string();
    let port = server.callback_port();
    let server = Arc::new(server);
    on_loopback(server.clone());

    let mut auth_url = url::Url::parse(&endpoints.auth_url)
        .map_err(|e| format!("无效的 OpenRouter 授权地址: {e}"))?;
    auth_url
        .query_pairs_mut()
        .append_pair("callback_url", &redirect_uri)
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
        detail: "已收到回调授权码，正在换取 OpenRouter API Key…".into(),
    });

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))?;
    let resp = http
        .post(&endpoints.exchange_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "code": callback.code,
            "code_verifier": verifier,
            "code_challenge_method": "S256",
        }))
        .send()
        .await
        .map_err(|e| format!("请求 OpenRouter 换取密钥失败: {e}"))?;
    let status = resp.status();
    let bytes = resp.bytes().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "OpenRouter 换取 API Key 失败 (HTTP {})",
            status.as_u16()
        ));
    }
    let reply: ExchangeReply =
        serde_json::from_slice(&bytes).map_err(|e| format!("解析 OpenRouter 密钥失败: {e}"))?;
    let api_key = reply.key.trim().to_string();
    if api_key.is_empty() {
        return Err("OpenRouter 返回了空的 API Key".into());
    }

    let fetched_label = match http
        .get(&endpoints.key_info_url)
        .header("Authorization", format!("Bearer {api_key}"))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r
            .json::<KeyInfoReply>()
            .await
            .ok()
            .map(|k| k.data.label.trim().to_string())
            .filter(|s| !s.is_empty()),
        _ => None,
    };
    let label =
        fetched_label.unwrap_or_else(|| format!("openrouter-{}", &short_sha256_hex(&api_key)[..6]));

    Ok(CandidateCredential {
        candidate_id: format!("openrouter:{}", short_sha256_hex(&api_key)),
        label: label.clone(),
        plan_name: "OpenRouter API Key".into(),
        base_url: endpoints.default_base_url.clone(),
        is_coding_plan: false,
        is_team_plan: false,
        selected_by_default: true,
        write: AuthorizedCredentialWrite {
            label,
            api_key,
            base_url: Some(endpoints.default_base_url.clone()),
            endpoint: Some("openai"),
            responses_api: Some(false),
            model: None,
            auth_mode: None,
            quota: Some(QuotaConfig {
                window_secs: 3600,
                max_tokens: 0,
                check_via: Some(QuotaSource::Openrouter),
            }),
            extra_headers: BTreeMap::new(),
            oauth_secret: None,
            group_base_url_override: None,
        },
    })
}
