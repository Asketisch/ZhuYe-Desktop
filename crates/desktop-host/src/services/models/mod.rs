//! Provider 模型清单拉取、连通性测试与目录能力查询服务。

mod abilities;
pub mod auth_probe;
mod auth_probe_special;
mod catalog;
pub mod catalog_store;
pub mod editor;
#[cfg(test)]
mod editor_tests;
mod google;
pub mod presets;
#[cfg(test)]
mod store_tests;
mod wire;

use std::time::Duration;

use futures::StreamExt;
use serde::Serialize;

pub use abilities::{ModelAbilitiesResult, lookup_model_abilities};
pub use auth_probe::{list_group_models, query_group_credential_quota, test_group_connection};
pub use catalog::{ProviderModelInfo, ProviderModelsResult};
pub use catalog_store::{
    ChatModelTarget, ConfiguredModelEntry, ModelCapabilityFlags, ModelInputFlags,
    ModelProvidersUiCatalog, ProviderUiMeta, collect_chat_model_targets, format_window_badge,
    normalize_context_window_key,
};
pub use presets::{
    ApiFormat, PresetCategory, PresetRegion, ProviderPreset, ProviderPresetFamily,
    ProviderPromoSlot, ResolvedPresetContext, SmartModelDefaults, default_promo_slots, find_preset,
    find_preset_family, infer_icon_key, is_zhipu_group, next_unique_group_id,
    provider_preset_families, provider_presets, resolve_preset_context, smart_model_defaults,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

pub(super) const MODELS_RESPONSE_MAX: u64 = 20 * 1024 * 1024;
pub(super) const CHAT_TEST_RESPONSE_MAX: u64 = 1024 * 1024;

pub(crate) const TEST_PROMPT: &str = "你好";
pub(crate) const TEST_MAX_TOKENS: u32 = 32;

pub(super) async fn read_bounded_body(resp: reqwest::Response, limit: u64) -> HostResult<Vec<u8>> {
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

pub(super) fn normalize_wire_target(base_url: &str, endpoint: &str) -> (String, &'static str) {
    let ep = endpoint.trim();
    if ep.eq_ignore_ascii_case("ollama") {
        let trimmed = base_url.trim().trim_end_matches('/');
        let base = if trimmed.is_empty() {
            "http://127.0.0.1:11434/v1".to_string()
        } else if trimmed.ends_with("/v1") {
            trimmed.to_string()
        } else {
            format!("{trimmed}/v1")
        };
        return (base, "openai");
    }
    let normalized_ep = match ep.to_ascii_lowercase().as_str() {
        "anthropic" => "anthropic",
        "google" => "google",
        "cursor" => "cursor",
        _ => "openai",
    };
    (base_url.to_string(), normalized_ep)
}

/// 按供应商界面格式拉取模型列表（兼容 `ollama` 与各主流协议端点）。
pub async fn list_provider_models_for_format(
    agent: &MinimalAgent,
    base_url: &str,
    api_key: &str,
    format: ApiFormat,
) -> HostResult<ProviderModelsResult> {
    let (endpoint, _) = format.to_endpoint_and_responses();
    let (norm_url, norm_ep) = normalize_wire_target(base_url, endpoint);
    list_provider_models(agent, &norm_url, api_key, norm_ep).await
}

/// 按供应商界面格式与 `responses_api` 开关发起轻量连通性测试。
pub async fn test_provider_connection(
    base_url: &str,
    api_key: &str,
    format: ApiFormat,
    model: &str,
) -> HostResult<ProviderChatTestResult> {
    let (endpoint, responses_api) = format.to_endpoint_and_responses();
    let (norm_url, norm_ep) = normalize_wire_target(base_url, endpoint);
    if !responses_api {
        return test_provider_chat(&norm_url, api_key, norm_ep, model).await;
    }
    let model = model.trim();
    if model.is_empty() {
        return Err(HostError {
            msg: "model is empty — fetch or enter a model first".into(),
        });
    }
    let base = norm_url.trim_end_matches('/');
    if base.is_empty() {
        return Err(HostError {
            msg: "base_url is empty".into(),
        });
    }
    let url = format!("{base}/responses");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| HostError {
            msg: format!("http client: {e}"),
        })?;
    let body_json = serde_json::json!({
        "model": model,
        "input": TEST_PROMPT,
        "max_output_tokens": TEST_MAX_TOKENS,
    });
    let req = wire::apply_auth(client.post(&url).json(&body_json), "openai", api_key, base);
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
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| HostError {
        msg: format!("failed to parse responses payload: {e}"),
    })?;
    let reply = v
        .get("output_text")
        .and_then(|t| t.as_str())
        .map(str::to_string)
        .or_else(|| {
            v.get("output")
                .and_then(|o| o.as_array())
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("content"))
                .and_then(|c| c.as_array())
                .and_then(|blocks| blocks.first())
                .and_then(|b| b.get("text"))
                .and_then(|t| t.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "ok".to_string());
    Ok(ProviderChatTestResult { reply })
}

/// 单个 Provider 熔断器只读诊断条目（供路由设置页监控与手动复位）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CircuitBreakerInfo {
    pub provider: String,
    pub state: String,
    pub consecutive_failures: u32,
    pub open_count: u32,
    pub retry_after_ms: Option<u64>,
}

/// 列出当前会话活跃 `ModelRegistry` 中的全部 Provider 熔断器快照。
pub fn list_circuit_breakers(agent: &MinimalAgent) -> Vec<CircuitBreakerInfo> {
    let Some(reg) = agent.inner.model_registry.lock().clone() else {
        return Vec::new();
    };
    let mut out: Vec<CircuitBreakerInfo> = reg
        .all_circuit_breakers()
        .into_iter()
        .map(|snap| {
            let state = match snap.state {
                zhuye_llm::CircuitState::Closed => "closed",
                zhuye_llm::CircuitState::Open => "open",
                zhuye_llm::CircuitState::HalfOpen => "half_open",
            }
            .to_string();
            CircuitBreakerInfo {
                provider: snap.provider,
                state,
                consecutive_failures: snap.consecutive_failures,
                open_count: snap.open_count,
                retry_after_ms: snap.retry_after_ms,
            }
        })
        .collect();
    out.sort_by(|a, b| a.provider.cmp(&b.provider));
    out
}

/// 手动复位指定 Provider 的熔断器为 `Closed` 状态，允许立刻重试恢复。
pub fn reset_circuit_breaker(agent: &MinimalAgent, provider: &str) {
    if let Some(reg) = agent.inner.model_registry.lock().clone() {
        reg.reset_circuit_breaker(provider);
    }
}
