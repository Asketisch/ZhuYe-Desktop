//! 线格式派发的纯逻辑 —— 模型清单 / 连通性测试共用的 URL 拼接、鉴权头
//! 与请求/响应投影,按 `endpoint` 分支(openai / anthropic / google)。
//!
//! `google`(Gemini)的专属细节(默认端点、版本段、`models/` 前缀归一、
//! generateContent 形态)在 `super::models_google`;清单条目解析与免费
//! 判定在 `super::model_catalog`。本模块只做端口间的一致性派发,命令体
//! 在 `super::models`。

use serde_json::Value;

use super::error::CommandError;
use super::models::{TEST_MAX_TOKENS, TEST_PROMPT};

/// 按接入端口施加鉴权头。
///
/// **空 `api_key` = 免 Key 端点** → **不发** Authorization 头。
/// 免 Key 的 OpenAI 兼容端点(免费模型池)对「空 Bearer」宽容、对「非空
/// 无效 token」严格 —— 少发一个头更稳。与 `zhuye-llm` 的 `OpenAIClient`
/// 同口径(那边也是空 key 不发头)。
pub(crate) fn apply_auth(
    req: reqwest::RequestBuilder,
    endpoint: &str,
    api_key: &str,
    base_url: &str,
) -> reqwest::RequestBuilder {
    let key = api_key.trim();
    match endpoint {
        // 智谱等兼容端点同样吃 Bearer。
        "openai" => {
            if key.is_empty() {
                req
            } else {
                req.header("Authorization", format!("Bearer {key}"))
            }
        }
        // Anthropic 用 x-api-key + 版本头(协议没有免 Key 形态)。
        "anthropic" => req
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        // Google:官方端点 x-goog-api-key / 第三方网关 Bearer(含空 key
        // 不发头),分派见 models_google。
        "google" => super::models_google::apply_auth(req, key, base_url),
        _ => req,
    }
}

/// 拼接模型列表 URL。base_url 允许带或不带 `/v1`(Anthropic),
/// 结尾 `/` 一律归一;`google` 允许空 base(= 官方默认端点)。
pub(crate) fn build_models_url(base_url: &str, endpoint: &str) -> Result<String, CommandError> {
    let base = base_url.trim_end_matches('/');
    match endpoint {
        "google" => Ok(super::models_google::models_url(base)),
        _ if base.is_empty() => Err(CommandError {
            msg: "base_url is empty".into(),
        }),
        "openai" => Ok(format!("{base}/models")),
        "anthropic" => {
            // 官方约定 https://api.anthropic.com(无 /v1);用户若已填 /v1 不重复追加。
            if base.ends_with("/v1") {
                Ok(format!("{base}/models"))
            } else {
                Ok(format!("{base}/v1/models"))
            }
        }
        other => Err(CommandError {
            msg: format!("unknown endpoint: {other} (expected anthropic | google | openai)"),
        }),
    }
}

/// 拼接 chat 测试 URL(与 models URL 同一套归一规则)。`model` 仅
/// `google` 用(generateContent 路径带模型段),其余端口忽略。
pub(crate) fn build_chat_test_url(
    base_url: &str,
    endpoint: &str,
    model: &str,
) -> Result<String, CommandError> {
    let base = base_url.trim_end_matches('/');
    match endpoint {
        "google" => Ok(super::models_google::chat_test_url(base, model)),
        _ if base.is_empty() => Err(CommandError {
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
        other => Err(CommandError {
            msg: format!("unknown endpoint: {other} (expected anthropic | google | openai)"),
        }),
    }
}

/// 构造测试请求体:单条用户消息,无 system、无 tools —— 避免拉起庞大
/// 提示词造成无效消耗。`google` 走 generateContent 形态(见 models_google)。
pub(crate) fn build_chat_test_body(endpoint: &str, model: &str) -> Value {
    if endpoint == "google" {
        return super::models_google::chat_test_body();
    }
    serde_json::json!({
        "model": model,
        "max_tokens": TEST_MAX_TOKENS,
        "messages": [{ "role": "user", "content": TEST_PROMPT }],
    })
}

/// 从三种端点的响应里提取文本回复。
pub(crate) fn parse_chat_test_reply(endpoint: &str, body: &[u8]) -> Result<String, CommandError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| CommandError {
        msg: format!("failed to parse chat response: {e}"),
    })?;
    let reply = match endpoint {
        // OpenAI:`choices[0].message.content`(可为 null)。
        "openai" => v
            .get("choices")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
        // Anthropic:`content[]` 里全部 text 块拼接。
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
        // Google:`candidates[0].content.parts[*]` 文本拼接。
        "google" => super::models_google::parse_json_chat_reply(&v)?,
        other => {
            return Err(CommandError {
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
        // 已带 /v1 的 anthropic base 不重复追加。
        assert_eq!(
            build_models_url("https://api.anthropic.com/v1", "anthropic").unwrap(),
            "https://api.anthropic.com/v1/models"
        );
        // google:空 base = 官方默认端点(唯一允许留空的端口)。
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
        // google:URL 带模型段 + generateContent;models/ 前缀归一。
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

        // google 分支走 generateContent 形态(细节断言在 models_google)。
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

        // content 为 null / 缺字段 → 空串而非报错。
        let null_content =
            serde_json::to_vec(&json!({ "choices": [{ "message": { "content": null } }] }))
                .unwrap();
        assert_eq!(parse_chat_test_reply("openai", &null_content).unwrap(), "");
    }

    /// 免 Key 端点 → **不发** Authorization 头。
    ///
    /// 免 Key 的 OpenAI 兼容端点(免费模型池)对「空 Bearer」宽容、对
    /// 「非空无效 token」严格 —— 发了反而可能被拒。此前这条路径直接报
    /// `api_key is empty`,GUI 连模型清单都拿不到。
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

    /// Anthropic 协议没有免 Key 形态 —— 仍发 x-api-key + 版本头。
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

    /// google 分支按官方/第三方分派鉴权头(细节断言在 models_google,
    /// 这里锁派发层入口正确)。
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
