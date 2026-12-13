//! 模型组多凭据（OAuth / `secret://` / 团队附加请求头）的模型拉取、连通性测试与配额探测。

use std::collections::BTreeMap;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use zhuye_config::{CredentialConfig, ModelGroupSection, build_client_auth};
use zhuye_llm::LlmError;
use zhuye_llm::auth::{
    AuthRequestProfile, HeaderAuthKind, ResolvedCredentialAuth, apply_resolved_auth,
    normalize_direct_chatgpt_responses_body, resolve_endpoint_url, send_with_auth_retry,
};
use zhuye_secrets::{SecretStore, parse_secret_uri};

use super::{
    ApiFormat, CHAT_TEST_RESPONSE_MAX, MODELS_RESPONSE_MAX, ProviderChatTestResult,
    ProviderModelsResult, TEST_MAX_TOKENS, TEST_PROMPT, catalog, normalize_wire_target,
    read_bounded_body, wire,
};
use crate::error::{HostError, HostResult};
use crate::services::config::{PlanQuotaSnapshot, make_quota_provider};
use crate::state::MinimalAgent;

/// 根据模型组配置与表单当前输入，挑选本次探测应当使用的凭据与基准端点。
pub(super) fn pick_probe_credential(
    group: Option<&ModelGroupSection>,
    preferred_label: Option<&str>,
    manual_base_url: &str,
    manual_api_key: &str,
) -> (CredentialConfig, String) {
    let trimmed_key = manual_api_key.trim();
    let trimmed_base = manual_base_url.trim();

    let chosen = group.and_then(|g| {
        if let Some(pref) = preferred_label {
            if let Some(c) = g.credentials.iter().find(|c| c.label == pref) {
                return Some(c.clone());
            }
        }
        g.credentials.first().cloned().or_else(|| {
            g.api_key.as_ref().map(|k| CredentialConfig {
                label: "default".into(),
                api_key: k.clone(),
                base_url: g.base_url.clone(),
                ..Default::default()
            })
        })
    });

    if !trimmed_key.is_empty()
        && parse_secret_uri(trimmed_key).is_none()
        && chosen.as_ref().is_none_or(|c| c.api_key != trimmed_key)
    {
        let fallback_base = if !trimmed_base.is_empty() {
            trimmed_base.to_string()
        } else {
            group.and_then(|g| g.base_url.clone()).unwrap_or_default()
        };
        return (
            CredentialConfig {
                label: "manual".into(),
                api_key: trimmed_key.to_string(),
                base_url: Some(fallback_base.clone()),
                ..Default::default()
            },
            fallback_base,
        );
    }

    if let Some(mut cred) = chosen {
        let base = if !trimmed_base.is_empty() {
            trimmed_base.to_string()
        } else {
            cred.base_url
                .clone()
                .or_else(|| group.and_then(|g| g.base_url.clone()))
                .unwrap_or_default()
        };
        if cred.base_url.is_none() && !base.is_empty() {
            cred.base_url = Some(base.clone());
        }
        return (cred, base);
    }

    (
        CredentialConfig {
            label: "manual".into(),
            api_key: trimmed_key.to_string(),
            base_url: (!trimmed_base.is_empty()).then(|| trimmed_base.to_string()),
            ..Default::default()
        },
        trimmed_base.to_string(),
    )
}

fn load_probe_context(
    agent: &MinimalAgent,
    group_id: &str,
    manual_base_url: &str,
    manual_api_key: &str,
) -> (CredentialConfig, String) {
    agent.read_cfg(|cfg| {
        let gid = group_id.trim();
        let group = cfg.model_group.iter().find(|g| g.id.trim() == gid);
        let preferred = if cfg.active.group.as_deref() == Some(gid) {
            cfg.active.credential.as_deref()
        } else {
            None
        };
        pick_probe_credential(group, preferred, manual_base_url, manual_api_key)
    })
}

/// 按模型组激活凭据（自动解析 `secret://` / OAuth / 团队附加头）拉取可用模型清单。
pub async fn list_group_models(
    agent: &MinimalAgent,
    group_id: &str,
    base_url: &str,
    api_key: &str,
    format: ApiFormat,
) -> HostResult<ProviderModelsResult> {
    let (cred, base_for_probe) = load_probe_context(agent, group_id, base_url, api_key);
    let (static_key, resolver) = build_client_auth(&cred);

    let (raw_ep, _) = format.to_endpoint_and_responses();
    let (norm_url, norm_ep) = normalize_wire_target(&base_for_probe, raw_ep);
    let client = build_http_client(Duration::from_secs(20))?;
    let cancel = CancellationToken::new();
    let extra_pairs: Vec<(String, String)> = cred
        .extra_headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    if norm_ep == "cursor" || cred.auth_mode.as_deref() == Some("oauth_cursor") {
        return super::auth_probe_special::list_cursor_models(
            &client,
            &norm_url,
            &static_key,
            resolver.as_ref(),
            &extra_pairs,
            &cancel,
        )
        .await;
    }
    if cred.auth_mode.as_deref() == Some("oauth_minimax")
        || norm_url.to_ascii_lowercase().contains("/mavis/")
    {
        return Ok(super::auth_probe_special::list_minimax_code_models(
            &client,
            &norm_url,
            &static_key,
            resolver.as_ref(),
            &cancel,
        )
        .await);
    }

    if resolver.is_none() && cred.extra_headers.is_empty() {
        return super::list_provider_models_for_format(
            agent,
            &base_for_probe,
            &cred.api_key,
            format,
        )
        .await;
    }

    let header_kind = header_kind_for(norm_ep);
    let extra = &cred.extra_headers;
    let has_resolver = resolver.is_some();

    let resp = send_with_auth_retry(&static_key, resolver.as_ref(), &cancel, |auth| {
        let eff_base = auth.base_url_override.as_deref().unwrap_or(&norm_url);
        let url = if auth.request_profile == AuthRequestProfile::GitHubCopilot {
            if eff_base.trim().is_empty() {
                return Err(LlmError::InvalidRequest {
                    message: "base_url is empty".into(),
                });
            }
            resolve_endpoint_url(eff_base, "/models", AuthRequestProfile::GitHubCopilot)
        } else {
            wire::build_models_url(eff_base, norm_ep)
                .map_err(|e| LlmError::InvalidRequest { message: e.msg })?
        };
        let req = apply_headers(
            client.get(&url),
            norm_ep,
            header_kind,
            auth,
            extra,
            has_resolver,
        );
        Ok(req)
    })
    .await
    .map_err(|e| HostError { msg: e.to_string() })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(HostError {
            msg: format!("authentication failed (HTTP {status}) — 请检查或重新登录授权凭据"),
        });
    }
    if !status.is_success() {
        let body = read_bounded_body(resp, MODELS_RESPONSE_MAX)
            .await
            .unwrap_or_default();
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(HostError {
            msg: format!("models endpoint HTTP {status}: {snippet}"),
        });
    }

    let body = read_bounded_body(resp, MODELS_RESPONSE_MAX).await?;
    let rules = catalog::free_model_rules(agent);
    let mut models = catalog::parse_models_response(norm_ep, &body, &rules)?;
    catalog::enrich_with_catalog(&mut models);
    Ok(ProviderModelsResult {
        endpoint: norm_ep.to_string(),
        models,
    })
}

/// 按模型组激活凭据（自动解析 `secret://` / OAuth / Direct Responses / Copilot）测试模型连通性。
pub async fn test_group_connection(
    agent: &MinimalAgent,
    group_id: &str,
    base_url: &str,
    api_key: &str,
    format: ApiFormat,
    model: &str,
) -> HostResult<ProviderChatTestResult> {
    let (cred, base_for_probe) = load_probe_context(agent, group_id, base_url, api_key);
    let (static_key, resolver) = build_client_auth(&cred);

    let model = model.trim();
    if model.is_empty() {
        return Err(HostError {
            msg: "model is empty — fetch or enter a model first".into(),
        });
    }
    let (raw_ep, default_responses) = format.to_endpoint_and_responses();
    let (norm_url, norm_ep) = normalize_wire_target(&base_for_probe, raw_ep);
    if norm_ep == "cursor" || cred.auth_mode.as_deref() == Some("oauth_cursor") {
        return super::auth_probe_special::test_cursor_connection(
            &norm_url,
            &static_key,
            resolver,
            model,
        )
        .await;
    }

    if resolver.is_none() && cred.extra_headers.is_empty() {
        return super::test_provider_connection(&base_for_probe, &cred.api_key, format, model)
            .await;
    }

    let use_responses = default_responses || cred.auth_mode.as_deref() == Some("oauth_openai");
    let header_kind = header_kind_for(norm_ep);
    let client = build_http_client(Duration::from_secs(30))?;
    let cancel = CancellationToken::new();
    let extra = &cred.extra_headers;
    let has_resolver = resolver.is_some();

    let mut used_responses = use_responses;
    let resp = send_with_auth_retry(&static_key, resolver.as_ref(), &cancel, |auth| {
        let eff_base = auth.base_url_override.as_deref().unwrap_or(&norm_url);
        if eff_base.trim().is_empty() && norm_ep != "google" {
            return Err(LlmError::InvalidRequest {
                message: "base_url is empty".into(),
            });
        }
        used_responses =
            use_responses || auth.request_profile == AuthRequestProfile::OpenAIChatGptDirect;
        let (url, body_json) = if used_responses && norm_ep == "openai" {
            let u = resolve_endpoint_url(eff_base, "/responses", auth.request_profile);
            let mut body = serde_json::json!({
                "model": model,
                "input": [{ "role": "user", "content": TEST_PROMPT }],
                "max_output_tokens": TEST_MAX_TOKENS,
            });
            if auth.request_profile == AuthRequestProfile::OpenAIChatGptDirect {
                normalize_direct_chatgpt_responses_body(&mut body);
            }
            (u, body)
        } else {
            let u = if norm_ep == "openai" {
                resolve_endpoint_url(eff_base, "/chat/completions", auth.request_profile)
            } else {
                wire::build_chat_test_url(eff_base, norm_ep, model)
                    .map_err(|e| LlmError::InvalidRequest { message: e.msg })?
            };
            (u, wire::build_chat_test_body(norm_ep, model))
        };
        let req = apply_headers(
            client.post(&url).json(&body_json),
            norm_ep,
            header_kind,
            auth,
            extra,
            has_resolver,
        );
        Ok(req)
    })
    .await
    .map_err(|e| HostError { msg: e.to_string() })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(HostError {
            msg: format!("authentication failed (HTTP {status}) — 请检查或重新登录授权凭据"),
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

    let is_sse = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("text/event-stream"));
    let body = read_bounded_body(resp, CHAT_TEST_RESPONSE_MAX).await?;
    let trimmed = body.trim_ascii_start();
    let looks_like_sse = is_sse || trimmed.starts_with(b"data:") || trimmed.starts_with(b"event:");
    let reply = if looks_like_sse {
        super::auth_probe_special::extract_sse_reply(&body)
    } else if used_responses && norm_ep == "openai" {
        super::auth_probe_special::parse_responses_json_reply(&body)?
    } else {
        wire::parse_chat_test_reply(norm_ep, &body)?
    };
    Ok(ProviderChatTestResult { reply })
}

/// 查询指定模型组某条凭据的剩余额度（自动展开 `secret://` 与团队附加请求头）。
pub async fn query_group_credential_quota(
    agent: &MinimalAgent,
    group_id: &str,
    label: &str,
) -> HostResult<PlanQuotaSnapshot> {
    let found = agent.read_cfg(|cfg| {
        let gid = group_id.trim();
        let g = cfg.model_group.iter().find(|g| g.id.trim() == gid)?;
        let c = g.credentials.iter().find(|c| c.label == label).cloned()?;
        let base = c
            .base_url
            .clone()
            .or_else(|| g.base_url.clone())
            .unwrap_or_default();
        let check_via = c.quota.as_ref().and_then(|q| q.check_via);
        Some((base, c.api_key, c.extra_headers, check_via))
    });

    let Some((base_url, raw_key, extra_headers, check_via)) = found else {
        return Err(HostError {
            msg: format!("未找到模型组 '{group_id}' 中的凭据 '{label}'"),
        });
    };
    let Some(src) = check_via else {
        return Err(HostError {
            msg: "当前凭据未配置配额查询源（quota.check_via）".into(),
        });
    };
    let via_str = serde_json::to_value(src)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let provider = make_quota_provider(&via_str)?;
    let resolved_key = resolve_secret_or_raw(&raw_key);

    let hdr_pairs: Vec<(String, String)> = extra_headers.into_iter().collect();

    match provider
        .query_with_headers(&base_url, &resolved_key, &hdr_pairs)
        .await
    {
        Ok(s) => Ok(PlanQuotaSnapshot {
            success: s.success,
            error: s.error,
            utilization: s.utilization,
            remaining_tokens: s.remaining_tokens,
            max_tokens: s.max_tokens,
            resets_at: s.resets_at.map(|dt| dt.to_rfc3339()),
            balance: s.balance,
            currency: s.currency,
        }),
        Err(e) => Ok(PlanQuotaSnapshot {
            success: false,
            error: Some(e.to_string()),
            utilization: None,
            remaining_tokens: None,
            max_tokens: None,
            resets_at: None,
            balance: None,
            currency: None,
        }),
    }
}

fn resolve_secret_or_raw(raw: &str) -> String {
    let Some(key) = parse_secret_uri(raw) else {
        return raw.to_string();
    };
    let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir()) else {
        return String::new();
    };
    if let Ok(Some(oauth)) = store.get_oauth(key) {
        return oauth.access_token;
    }
    store.get(key).ok().flatten().unwrap_or_default()
}

fn header_kind_for(norm_ep: &str) -> HeaderAuthKind {
    match norm_ep {
        "anthropic" => HeaderAuthKind::XApiKey,
        "google" => HeaderAuthKind::XGoogApiKey,
        _ => HeaderAuthKind::Bearer,
    }
}

fn build_http_client(timeout: Duration) -> HostResult<reqwest::Client> {
    if timeout == Duration::from_secs(20) {
        return Ok(crate::http_client::shared_20s().clone());
    }
    if timeout == Duration::from_secs(30) {
        return Ok(crate::http_client::shared_30s().clone());
    }
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| HostError {
            msg: format!("http client: {e}"),
        })
}

fn apply_headers(
    mut req: reqwest::RequestBuilder,
    norm_ep: &str,
    header_kind: HeaderAuthKind,
    auth: &ResolvedCredentialAuth,
    extra: &BTreeMap<String, String>,
    has_resolver: bool,
) -> reqwest::RequestBuilder {
    req = apply_resolved_auth(req, header_kind, auth);
    if norm_ep == "anthropic" {
        req = req.header("anthropic-version", "2023-06-01");
    }
    if !has_resolver {
        for (k, v) in extra {
            req = req.header(k, v);
        }
    }
    req
}

#[cfg(test)]
#[path = "auth_probe_tests.rs"]
mod tests;
