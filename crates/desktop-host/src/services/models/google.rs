//! Google AI (Gemini) 线格式（`endpoint = "google"`）纯逻辑分支。

use serde_json::{Value, json};
use zhuye_llm::{FreeModelRules, ModelInfo};

use super::catalog::ProviderModelInfo;
use super::{TEST_MAX_TOKENS, TEST_PROMPT};
use crate::error::{HostError, HostResult};

pub(super) const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com";
const DEFAULT_API_VERSION: &str = "v1beta";

pub(super) fn is_official_base(base_url: &str) -> bool {
    let base = base_url.trim_end_matches('/');
    base.is_empty() || base.contains("generativelanguage.googleapis.com")
}

pub(super) fn normalize_model_id(model: &str) -> &str {
    model.strip_prefix("models/").unwrap_or(model)
}

pub(super) fn endpoint_url(base_url: &str, path: &str) -> String {
    let base = if base_url.trim().is_empty() {
        DEFAULT_BASE_URL
    } else {
        base_url
    }
    .trim_end_matches('/');
    let last = base.rsplit('/').next().unwrap_or("");
    let is_version_segment = matches!(last, "v1" | "v1beta" | "v1alpha" | "v1beta1");
    if is_version_segment {
        format!("{base}{path}")
    } else {
        format!("{base}/{DEFAULT_API_VERSION}{path}")
    }
}

pub(super) fn models_url(base_url: &str) -> String {
    endpoint_url(base_url, "/models")
}

pub(super) fn chat_test_url(base_url: &str, model: &str) -> String {
    endpoint_url(
        base_url,
        &format!("/models/{}:generateContent", normalize_model_id(model)),
    )
}

pub(super) fn apply_auth(
    req: reqwest::RequestBuilder,
    api_key: &str,
    base_url: &str,
) -> reqwest::RequestBuilder {
    let key = api_key.trim();
    if key.is_empty() {
        return req;
    }
    if is_official_base(base_url) {
        req.header("x-goog-api-key", key)
    } else {
        req.header("Authorization", format!("Bearer {key}"))
    }
}

pub(super) fn chat_test_body() -> Value {
    json!({
        "contents": [{ "role": "user", "parts": [{ "text": TEST_PROMPT }] }],
        "generationConfig": { "maxOutputTokens": TEST_MAX_TOKENS },
    })
}

pub(super) fn parse_json_chat_reply(v: &Value) -> HostResult<String> {
    let reply = v
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    Ok(reply)
}

pub(super) fn parse_models(
    body: &[u8],
    rules: &FreeModelRules,
) -> HostResult<Vec<ProviderModelInfo>> {
    let v: Value = serde_json::from_slice(body).map_err(|e| HostError {
        msg: format!("failed to parse models response: {e}"),
    })?;
    let data = v
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or_else(|| HostError {
            msg: "models response missing 'models' array".into(),
        })?;
    let mut out = Vec::with_capacity(data.len());
    for item in data {
        let Some(raw_name) = item.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        if let Some(methods) = item
            .get("supportedGenerationMethods")
            .and_then(|m| m.as_array())
        {
            let usable = methods
                .iter()
                .filter_map(|m| m.as_str())
                .any(|m| m == "generateContent");
            if !usable {
                continue;
            }
        }
        let id = normalize_model_id(raw_name).to_string();
        let display_name = item
            .get("displayName")
            .and_then(|d| d.as_str())
            .unwrap_or(&id)
            .to_string();
        let context_window = item
            .get("inputTokenLimit")
            .and_then(|n| n.as_u64())
            .map(|n| n as u32);
        let max_output_tokens = item
            .get("outputTokenLimit")
            .and_then(|n| n.as_u64())
            .map(|n| n as u32);
        let catalog_entry = ModelInfo {
            id: id.clone(),
            context_window,
            is_free: None,
            efforts: None,
            owned_by: Some("google".to_string()),
            supports_vision: None,
            max_output_tokens,
            free_tier: None,
        };
        out.push(ProviderModelInfo {
            is_free: rules.classify(&catalog_entry),
            id,
            display_name,
            supports_vision: None,
            context_window: catalog_entry.context_window,
            max_output_tokens: catalog_entry.max_output_tokens,
            supports_reasoning: None,
            effort_levels: None,
            tos_sensitive: None,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 端点url补默认版本段与官方兜底() {
        assert_eq!(
            models_url(""),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(
            models_url("https://generativelanguage.googleapis.com/v1beta"),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(
            models_url("https://proxy.test/gemini/v1alpha/"),
            "https://proxy.test/gemini/v1alpha/models"
        );
        assert_eq!(
            models_url("https://proxy.test/gemini"),
            "https://proxy.test/gemini/v1beta/models"
        );
    }

    #[test]
    fn 测试url剥models前缀并挂generatecontent() {
        assert_eq!(
            chat_test_url("", "gemini-2.5-flash"),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            chat_test_url("https://proxy.test", "models/gemini-2.5-flash"),
            "https://proxy.test/v1beta/models/gemini-2.5-flash:generateContent"
        );
    }

    #[test]
    fn 鉴权官方走goog头第三方走bearer() {
        let req = apply_auth(
            reqwest::Client::new().get("https://generativelanguage.googleapis.com/v1beta/models"),
            "g-key",
            "",
        )
        .build()
        .unwrap();
        assert_eq!(
            req.headers()
                .get("x-goog-api-key")
                .unwrap()
                .to_str()
                .unwrap(),
            "g-key"
        );
        let req = apply_auth(
            reqwest::Client::new().get("https://proxy.test/v1beta/models"),
            "sk-proxy",
            "https://proxy.test",
        )
        .build()
        .unwrap();
        assert_eq!(
            req.headers()
                .get("authorization")
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer sk-proxy"
        );
        let req = apply_auth(
            reqwest::Client::new().get("https://proxy.test/v1beta/models"),
            "  ",
            "https://proxy.test",
        )
        .build()
        .unwrap();
        assert!(req.headers().get("authorization").is_none());
        assert!(req.headers().get("x-goog-api-key").is_none());
    }

    #[test]
    fn 测试请求体极简无system无tools() {
        let body = chat_test_body();
        assert!(
            body.get("systemInstruction").is_none(),
            "不得携带 system 提示词"
        );
        assert!(body.get("tools").is_none(), "不得携带 tools 定义");
        assert_eq!(body["generationConfig"]["maxOutputTokens"], TEST_MAX_TOKENS);
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["text"], TEST_PROMPT);
    }

    #[test]
    fn 测试回复从candidates提取文本() {
        let v = json!({
            "candidates": [{
                "content": { "parts": [{ "text": "你好" }, { "text": "！" }] }
            }]
        });
        assert_eq!(parse_json_chat_reply(&v).unwrap(), "你好！");
        assert_eq!(
            parse_json_chat_reply(&json!({ "candidates": [] })).unwrap(),
            ""
        );
    }

    #[test]
    fn 模型清单剥前缀并过滤不可对话条目() {
        let body = serde_json::to_vec(&json!({
            "models": [
                {
                    "name": "models/gemini-2.5-pro",
                    "displayName": "Gemini 2.5 Pro",
                    "inputTokenLimit": 1048576,
                    "outputTokenLimit": 65536,
                    "supportedGenerationMethods": ["generateContent", "countTokens"]
                },
                {
                    "name": "models/text-embedding-004",
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    "name": "models/gemini-flash-latest",
                    "displayName": "Gemini Flash"
                },
                {
                    "displayName": "???"
                }
            ]
        }))
        .unwrap();
        let models = parse_models(&body, &FreeModelRules::default()).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-2.5-pro");
        assert_eq!(models[0].display_name, "Gemini 2.5 Pro");
        assert_eq!(models[0].context_window, Some(1048576));
        assert_eq!(models[0].max_output_tokens, Some(65536));
        assert_eq!(models[1].id, "gemini-flash-latest");
        assert_eq!(models[1].context_window, None);
    }

    #[test]
    fn 清单响应缺models数组报错() {
        let body = serde_json::to_vec(&json!({ "data": [] })).unwrap();
        let err = parse_models(&body, &FreeModelRules::default()).unwrap_err();
        assert!(err.msg.contains("missing 'models'"));
    }
}
