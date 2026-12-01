//! 线格式派发的纯逻辑 —— 模型清单 / 连通性测试共用的 URL 拼接、鉴权头与响应投影。

use serde_json::Value;

use super::{TEST_MAX_TOKENS, TEST_PROMPT};
use crate::error::{HostError, HostResult};

pub(super) fn apply_auth(
    req: reqwest::RequestBuilder,
    endpoint: &str,
    api_key: &str,
    base_url: &str,
) -> reqwest::RequestBuilder {
    let key = api_key.trim();
    match endpoint {
        "openai" => {
            if key.is_empty() {
                req
            } else {
                req.header("Authorization", format!("Bearer {key}"))
            }
        }
        "anthropic" => req
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        "google" => super::google::apply_auth(req, key, base_url),
        _ => req,
    }
}

pub(super) fn build_models_url(base_url: &str, endpoint: &str) -> HostResult<String> {
    let base = base_url.trim_end_matches('/');
    match endpoint {
        "google" => Ok(super::google::models_url(base)),
        _ if base.is_empty() => Err(HostError {
            msg: "base_url is empty".into(),
        }),
        "openai" => Ok(format!("{base}/models")),
        "anthropic" => {
            if base.ends_with("/v1") {
                Ok(format!("{base}/models"))
            } else {
                Ok(format!("{base}/v1/models"))
            }
        }
        other => Err(HostError {
            msg: format!("unknown endpoint: {other} (expected anthropic | google | openai)"),
        }),
    }
}

pub(super) fn build_chat_test_url(
    base_url: &str,
    endpoint: &str,
    model: &str,
) -> HostResult<String> {
    let base = base_url.trim_end_matches('/');
    match endpoint {
        "google" => Ok(super::google::chat_test_url(base, model)),
        _ if base.is_empty() => Err(HostError {
            msg: "base_url is empty".into(),
        }),
        "openai" => Ok(format!("{base}/chat/completions")),
        "anthropic" => {
            if base.ends_with("/v1") {
                Ok(format!("{base}/messages"))
            } else {
                Ok(format!("{base}/v1/messages"))
            }
        }
        other => Err(HostError {
            msg: format!("unknown endpoint: {other} (expected anthropic | google | openai)"),
        }),
    }
}

pub(super) fn build_chat_test_body(endpoint: &str, model: &str) -> Value {
    if endpoint == "google" {
        return super::google::chat_test_body();
    }
    serde_json::json!({
        "model": model,
        "max_tokens": TEST_MAX_TOKENS,
        "messages": [{ "role": "user", "content": TEST_PROMPT }],
    })
}

pub(super) fn parse_chat_test_reply(endpoint: &str, body: &[u8]) -> HostResult<String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| HostError {
        msg: format!("failed to parse chat response: {e}"),
    })?;
    let reply = match endpoint {
        "openai" => v
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        "anthropic" => v
            .get("content")
            .and_then(|c| c.as_array())
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default(),
        "google" => super::google::parse_json_chat_reply(&v)?,
        other => {
            return Err(HostError {
                msg: format!("unknown endpoint: {other}"),
            });
        }
    };
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn models_url_by_endpoint() {
        assert_eq!(
            build_models_url("https://api.openai.com/v1/", "openai").unwrap(),
            "https://api.openai.com/v1/models"
        );
        assert_eq!(
            build_models_url("https://api.anthropic.com", "anthropic").unwrap(),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            build_models_url("https://api.anthropic.com/v1", "anthropic").unwrap(),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            build_models_url("", "google").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(
            build_models_url("https://proxy.test/gemini/", "google").unwrap(),
            "https://proxy.test/gemini/v1beta/models"
        );
        assert!(build_models_url("", "openai").is_err());
        assert!(build_models_url("https://x", "ollama").is_err());
    }

    #[test]
    fn chat_test_url_by_endpoint() {
        assert_eq!(
            build_chat_test_url("https://api.openai.com/v1", "openai", "gpt-4o").unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            build_chat_test_url("https://api.anthropic.com", "anthropic", "claude").unwrap(),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            build_chat_test_url("", "google", "gemini-2.5-flash").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            build_chat_test_url("https://proxy.test", "google", "models/gemini-2.5-flash").unwrap(),
            "https://proxy.test/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert!(build_chat_test_url("", "openai", "gpt-4o").is_err());
        assert!(build_chat_test_url("https://x", "zenmux", "m").is_err());
    }

    #[test]
    fn chat_test_body_is_minimal_no_system_no_tools() {
        let body = build_chat_test_body("openai", "gpt-4o");
        assert_eq!(body["model"], "gpt-4o");
        assert_eq!(body["max_tokens"], TEST_MAX_TOKENS);
        assert!(body.get("system").is_none(), "不得携带 system 提示词");
        assert!(body.get("tools").is_none(), "不得携带 tools 定义");
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], TEST_PROMPT);

        let gbody = build_chat_test_body("google", "gemini-2.5-flash");
        assert!(gbody.get("messages").is_none());
        assert_eq!(
            gbody["generationConfig"]["maxOutputTokens"],
            TEST_MAX_TOKENS
        );
    }

    #[test]
    fn chat_test_reply_parsing() {
        let openai = serde_json::to_vec(&json!({
            "choices": [{ "message": { "role": "assistant", "content": "你好！有什么可以帮你？" } }]
        }))
        .unwrap();
        assert_eq!(
            parse_chat_test_reply("openai", &openai).unwrap(),
            "你好！有什么可以帮你？"
        );

        let anthropic = serde_json::to_vec(&json!({
            "content": [
                { "type": "text", "text": "你好" },
                { "type": "text", "text": "！" }
            ]
        }))
        .unwrap();
        assert_eq!(
            parse_chat_test_reply("anthropic", &anthropic).unwrap(),
            "你好！"
        );

        let google = serde_json::to_vec(&json!({
            "candidates": [{ "content": { "parts": [{ "text": "你好！" }] } }]
        }))
        .unwrap();
        assert_eq!(parse_chat_test_reply("google", &google).unwrap(), "你好！");

        let null_content =
            serde_json::to_vec(&json!({ "choices": [{ "message": { "content": null } }] }))
                .unwrap();
        assert_eq!(parse_chat_test_reply("openai", &null_content).unwrap(), "");
    }

    #[test]
    fn 免key端点不发authorization头() {
        let req = apply_auth(
            reqwest::Client::new().get("https://example.test/v1/models"),
            "openai",
            "",
            "https://example.test/v1",
        )
        .build()
        .unwrap();
        assert!(
            req.headers().get("authorization").is_none(),
            "空 key 不应发 Authorization 头"
        );
    }

    #[test]
    fn 有key时发bearer头() {
        let req = apply_auth(
            reqwest::Client::new().get("https://example.test/v1/models"),
            "openai",
            "sk-test",
            "https://example.test/v1",
        )
        .build()
        .unwrap();
        assert_eq!(
            req.headers()
                .get("authorization")
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer sk-test"
        );
    }

    #[test]
    fn anthropic始终发版本头() {
        let req = apply_auth(
            reqwest::Client::new().get("https://example.test/v1/models"),
            "anthropic",
            "sk-ant",
            "https://example.test/v1",
        )
        .build()
        .unwrap();
        assert_eq!(
            req.headers().get("x-api-key").unwrap().to_str().unwrap(),
            "sk-ant"
        );
        assert_eq!(
            req.headers()
                .get("anthropic-version")
                .unwrap()
                .to_str()
                .unwrap(),
            "2023-06-01"
        );
    }

    #[test]
    fn google按base分派官方goog头() {
        let req = apply_auth(
            reqwest::Client::new().get("https://generativelanguage.googleapis.com/v1beta/models"),
            "google",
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
            "google",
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
    }
}
