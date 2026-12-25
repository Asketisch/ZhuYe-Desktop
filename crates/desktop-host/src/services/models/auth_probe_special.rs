//! MiniMax Code（Mavis）与 Cursor Connect 专用模型拉取与连通性探测。

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use zhuye_llm::auth::{
    AuthRequestProfile, CredentialAuthResolver, resolve_endpoint_url, send_with_auth_retry,
};
use zhuye_llm::{
    ChatEvent, ChatMessage, ChatRequest, ContentBlock, CursorClient, CursorConfig, ModelClient,
    UserContent,
};

use super::{
    ProviderChatTestResult, ProviderModelInfo, ProviderModelsResult, TEST_PROMPT, catalog,
};
use crate::error::{HostError, HostResult};

const CURSOR_USER_AGENT: &str = "connect-es/1.6.1";
const CURSOR_CLIENT_VERSION: &str = "cli-2026.09.23-86fc751";

/// 拉取 Cursor 账号可用模型目录（Connect JSON `AiService/AvailableModels`）。
pub(super) async fn list_cursor_models(
    client: &reqwest::Client,
    base_url: &str,
    static_key: &str,
    resolver: Option<&Arc<dyn CredentialAuthResolver>>,
    extra_headers: &[(String, String)],
    cancel: &CancellationToken,
) -> HostResult<ProviderModelsResult> {
    let base_owned = base_url.trim_end_matches('/').to_string();
    let resp = send_with_auth_retry(static_key, resolver, cancel, |auth| {
        let eff_base = auth
            .base_url_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&base_owned);
        let url = resolve_endpoint_url(
            eff_base,
            "/aiserver.v1.AiService/AvailableModels",
            AuthRequestProfile::CursorConnect,
        );
        let mut req = client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Connect-Protocol-Version", "1")
            .header("User-Agent", CURSOR_USER_AGENT)
            .header("x-cursor-client-version", CURSOR_CLIENT_VERSION)
            .header("x-cursor-client-type", "cli")
            .header("x-ghost-mode", "true")
            .json(&serde_json::json!({
                "useModelParameters": true,
                "doNotUseMarkdown": true,
            }));
        if !auth.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", auth.token));
        }
        for (k, v) in &auth.extra_headers {
            req = req.header(k, v);
        }
        if resolver.is_none() {
            for (k, v) in extra_headers {
                req = req.header(k, v);
            }
        }
        Ok(req)
    })
    .await
    .map_err(|e| HostError { msg: e.to_string() })?;

    let status = resp.status();
    if !status.is_success() {
        let bytes = super::read_bounded_body(resp, 16 * 1024)
            .await
            .unwrap_or_default();
        let txt = String::from_utf8_lossy(&bytes);
        return Err(HostError {
            msg: format!("Cursor 模型目录读取失败 (HTTP {}): {txt}", status.as_u16()),
        });
    }
    let body_bytes = super::read_bounded_body(resp, 4 * 1024 * 1024).await?;
    let body: Value = serde_json::from_slice(&body_bytes).map_err(|e| HostError {
        msg: format!("解析 Cursor 模型目录失败: {e}"),
    })?;
    let mut models = Vec::new();
    for item in body
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = item
            .get("name")
            .or_else(|| item.get("modelId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let max_ctx = item
            .get("maxTokenLength")
            .or_else(|| item.get("contextWindow"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        models.push(ProviderModelInfo {
            id: id.to_string(),
            display_name: id.to_string(),
            context_window: max_ctx,
            max_output_tokens: None,
            supports_vision: item
                .get("supportsImages")
                .and_then(Value::as_bool)
                .or(Some(true)),
            supports_reasoning: item.get("supportsThinking").and_then(Value::as_bool),
            is_free: Some(false),
            effort_levels: None,
            tos_sensitive: None,
        });
    }
    catalog::enrich_with_catalog(&mut models);
    Ok(ProviderModelsResult {
        endpoint: "cursor".into(),
        models,
    })
}

/// 经由真实 `CursorClient`（Connect + Protobuf `RunSSE` + `BidiAppend`）执行连通性探测。
pub(super) async fn test_cursor_connection(
    base_url: &str,
    static_key: &str,
    resolver: Option<Arc<dyn CredentialAuthResolver>>,
    model: &str,
) -> HostResult<ProviderChatTestResult> {
    let cfg = CursorConfig {
        api_key: static_key.to_string(),
        base_url: (!base_url.trim().is_empty()).then(|| base_url.to_string()),
        timeout: Duration::from_secs(30),
    };
    let mut client = CursorClient::new(cfg).map_err(|e| HostError { msg: e.to_string() })?;
    if let Some(r) = resolver {
        client = client.with_auth_resolver(r);
    }
    let req = ChatRequest {
        model: model.trim().to_string(),
        messages: vec![ChatMessage::User(UserContent {
            blocks: vec![ContentBlock::text(TEST_PROMPT)],
        })],
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let mut stream = client
        .stream(req, cancel)
        .await
        .map_err(|e| HostError { msg: e.to_string() })?;
    let mut reply = String::new();
    while let Some(ev) = stream.next().await {
        match ev.map_err(|e| HostError { msg: e.to_string() })? {
            ChatEvent::ContentDelta(t) => reply.push_str(&t),
            ChatEvent::AgentMessage { text } => reply = text,
            ChatEvent::Error(e) => return Err(HostError { msg: e.to_string() }),
            ChatEvent::MessageStop | ChatEvent::MessageStopTruncated { .. } => break,
            _ => {}
        }
    }
    if reply.trim().is_empty() {
        reply = "ok".into();
    }
    Ok(ProviderChatTestResult { reply })
}

/// 拉取 MiniMax Code（Mavis）动态模型配置：优先携带 OAuth，若 401/403 则自动匿名回查公开目录，最后回落内置清单。
pub(super) async fn list_minimax_code_models(
    client: &reqwest::Client,
    base_url: &str,
    static_key: &str,
    resolver: Option<&Arc<dyn CredentialAuthResolver>>,
    cancel: &CancellationToken,
) -> ProviderModelsResult {
    let origin = url::Url::parse(base_url)
        .ok()
        .and_then(|u| {
            let host = u.host_str()?;
            Some(match u.port() {
                Some(port) => format!("{}://{host}:{port}", u.scheme()),
                None => format!("{}://{host}", u.scheme()),
            })
        })
        .unwrap_or_else(|| "https://agent.minimax.cn".into());
    let region = if origin.contains(".io") { "en" } else { "cn" };
    let url = format!("{origin}/mavis/api/v1/models?region={region}&buildEnv=prod");

    let auth_resp = send_with_auth_retry(static_key, resolver, cancel, |auth| {
        let mut req = client.get(&url).header("Accept", "application/json");
        if !auth.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", auth.token));
        }
        Ok(req)
    })
    .await
    .ok();

    let resp = match auth_resp {
        Some(r) if r.status().is_success() => Some(r),
        Some(r)
            if r.status() == reqwest::StatusCode::UNAUTHORIZED
                || r.status() == reqwest::StatusCode::FORBIDDEN =>
        {
            client
                .get(&url)
                .header("Accept", "application/json")
                .send()
                .await
                .ok()
                .filter(|r2| r2.status().is_success())
        }
        None => client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .ok()
            .filter(|r2| r2.status().is_success()),
        _ => None,
    };

    let mut models = Vec::new();
    if let Some(resp) = resp
        && let Ok(v) = resp.json::<Value>().await
        && let Some(prov) = v
            .get("providers")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|p| p.get("providerId").and_then(Value::as_str) == Some("minimax"))
            })
        && let Some(cfg_models) = prov
            .get("config")
            .and_then(|c| c.get("models"))
            .and_then(Value::as_object)
    {
        for (id, meta) in cfg_models {
            let disp = meta
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(id);
            let modality_image = meta
                .get("modalities")
                .and_then(|m| m.get("input"))
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|x| x.as_str() == Some("image")));
            let supports_vision = meta
                .get("attachment")
                .and_then(Value::as_bool)
                .map(|b| b || modality_image);
            models.push(ProviderModelInfo {
                id: id.clone(),
                display_name: disp.to_string(),
                context_window: meta
                    .get("limit")
                    .and_then(|l| l.get("context"))
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                max_output_tokens: meta
                    .get("limit")
                    .and_then(|l| l.get("output"))
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                supports_vision,
                supports_reasoning: meta.get("reasoning").and_then(Value::as_bool),
                is_free: Some(false),
                effort_levels: None,
                tos_sensitive: None,
            });
        }
    }

    if models.is_empty() {
        for (id, ctx, out, vision) in [
            ("MiniMax-M3.1-Flash-Preview", 1_048_576, 524_288, true),
            ("MiniMax-M3", 1_048_576, 524_288, true),
            ("MiniMax-M2.7", 200_000, 128_000, false),
            ("MiniMax-M2.7-highspeed", 200_000, 128_000, false),
        ] {
            models.push(ProviderModelInfo {
                id: id.into(),
                display_name: id.into(),
                context_window: Some(ctx),
                max_output_tokens: Some(out),
                supports_vision: Some(vision),
                supports_reasoning: Some(true),
                is_free: Some(false),
                effort_levels: None,
                tos_sensitive: None,
            });
        }
    }

    catalog::enrich_with_catalog(&mut models);
    ProviderModelsResult {
        endpoint: "anthropic".into(),
        models,
    }
}

pub(super) fn parse_responses_json_reply(body: &[u8]) -> HostResult<String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| HostError {
        msg: format!("failed to parse responses payload: {e}"),
    })?;
    Ok(v.get("output_text")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            v.get("output")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("content"))
                .and_then(Value::as_array)
                .and_then(|blocks| blocks.first())
                .and_then(|b| b.get("text"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| "ok".into()))
}

pub(super) fn extract_sse_reply(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let mut acc = String::new();
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        if let Ok(v) = serde_json::from_str::<Value>(data) {
            if let Some(delta) = v.get("delta").and_then(Value::as_str) {
                acc.push_str(delta);
            } else if let Some(t) = v
                .get("response")
                .and_then(|r| r.get("output_text"))
                .and_then(Value::as_str)
            {
                acc = t.to_string();
            }
        }
    }
    if acc.is_empty() { "ok".into() } else { acc }
}
