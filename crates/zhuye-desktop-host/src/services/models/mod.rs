//! Provider 模型清单拉取、连通性测试与目录能力查询服务。

mod abilities;
mod catalog;
mod google;
mod wire;

use std::time::Duration;

use futures::StreamExt;
use serde::Serialize;

pub use abilities::{ModelAbilitiesResult, lookup_model_abilities};
pub use catalog::{ProviderModelInfo, ProviderModelsResult};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const MODELS_RESPONSE_MAX: u64 = 20 * 1024 * 1024;
const CHAT_TEST_RESPONSE_MAX: u64 = 1024 * 1024;

pub(crate) const TEST_PROMPT: &str = "你好";
pub(crate) const TEST_MAX_TOKENS: u32 = 32;

async fn read_bounded_body(resp: reqwest::Response, limit: u64) -> HostResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| HostError {
            msg: format!("failed to read response: {error}"),
        })?;
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > limit {
            return Err(HostError {
                msg: format!("response exceeds {limit} byte limit"),
            });
        }
    }
    Ok(bytes)
}

/// 拉取指定 `base_url` + `api_key` 下的可用模型列表（OpenAI / Anthropic / Google），
/// 并通过 `models.dev` 目录补全空缺能力字段。
pub async fn list_provider_models(
    agent: &MinimalAgent,
    base_url: &str,
    api_key: &str,
    endpoint: &str,
) -> HostResult<ProviderModelsResult> {
    let key = api_key.trim();
    if key.is_empty() && endpoint != "openai" {
        return Err(HostError {
            msg: "api_key is empty — Anthropic / Google 协议需要 key(OpenAI 兼容端点可留空表示免 Key)"
                .into(),
        });
    }
    let url = wire::build_models_url(base_url, endpoint)?;
    let rules = catalog::free_model_rules(agent);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| HostError {
            msg: format!("http client: {e}"),
        })?;
    let mut req = client.get(&url);
    req = wire::apply_auth(req, endpoint, key, base_url);
    let resp = req
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| HostError {
            msg: format!("network error: {e}"),
        })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(HostError {
            msg: format!("authentication failed (HTTP {status}) — check the API key"),
        });
    }
    if !status.is_success() {
        let body = read_bounded_body(resp, MODELS_RESPONSE_MAX)
            .await
            .unwrap_or_default();
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(HostError {
            msg: format!("API error (HTTP {status}): {snippet}"),
        });
    }
    let body = read_bounded_body(resp, MODELS_RESPONSE_MAX).await?;
    let mut models = catalog::parse_models_response(endpoint, &body, &rules)?;
    catalog::enrich_with_catalog(&mut models);
    tracing::info!(endpoint = %endpoint, count = models.len(), "provider models listed");
    agent.spawn_task(async {
        if let Err(e) = zhuye_llm::refresh_if_stale().await {
            tracing::warn!("models.dev 目录刷新失败(继续用旧数据): {e}");
        }
    });
    Ok(ProviderModelsResult {
        endpoint: endpoint.to_string(),
        models,
    })
}

/// 连通性测试结果。
#[derive(Debug, Clone, Serialize)]
pub struct ProviderChatTestResult {
    pub reply: String,
}

/// 向 provider 发送一条极简「你好」测试消息，验证鉴权/网络/响应解析链路。
pub async fn test_provider_chat(
    base_url: &str,
    api_key: &str,
    endpoint: &str,
    model: &str,
) -> HostResult<ProviderChatTestResult> {
    let key = api_key.trim();
    if key.is_empty() && endpoint != "openai" {
        return Err(HostError {
            msg: "api_key is empty — Anthropic / Google 协议需要 key(OpenAI 兼容端点可留空表示免 Key)"
                .into(),
        });
    }
    if model.trim().is_empty() {
        return Err(HostError {
            msg: "model is empty — fetch or enter a model first".into(),
        });
    }
    let url = wire::build_chat_test_url(base_url, endpoint, model.trim())?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| HostError {
            msg: format!("http client: {e}"),
        })?;
    let mut req = client
        .post(&url)
        .json(&wire::build_chat_test_body(endpoint, model.trim()));
    req = wire::apply_auth(req, endpoint, key, base_url);
    let resp = req.send().await.map_err(|e| HostError {
        msg: format!("network error: {e}"),
    })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(HostError {
            msg: format!("authentication failed (HTTP {status}) — check the API key"),
        });
    }
    if !status.is_success() {
        let body = read_bounded_body(resp, CHAT_TEST_RESPONSE_MAX)
            .await
            .unwrap_or_default();
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(HostError {
            msg: format!("API error (HTTP {status}): {snippet}"),
        });
    }
    let body = read_bounded_body(resp, CHAT_TEST_RESPONSE_MAX).await?;
    let reply = wire::parse_chat_test_reply(endpoint, &body)?;
    tracing::info!(endpoint = %endpoint, reply_len = reply.len(), "provider chat test ok");
    Ok(ProviderChatTestResult { reply })
}
