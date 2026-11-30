//! Google AI (Gemini) 线格式（`endpoint = "google"`）的纯逻辑分支 ——
//! 模型清单 / 连通性测试共用的 URL 拼接、鉴权、请求体与响应解析。
//!
//! 与引擎 `zhuye-llm::providers::google` 同口径：
//! - 默认端点 `https://generativelanguage.googleapis.com`（`base_url`
//!   留空 = 官方端点）；鉴权分派：官方端点用 `x-goog-api-key`，第三方
//!   Gemini 兼容网关用 `Authorization: Bearer`；空 key 一律**不发**头
//!   （免 Key 的本地网关对「空凭据」宽容、对「非空无效 token」严格）。
//! - 版本段：base 已带 `v1` / `v1beta` / `v1alpha` / `v1beta1` 时直接接
//!   path，否则补默认 `v1beta`（Gemini 版本段带字母后缀，OpenAI 的
//!   `/v1` 归一规则识别不了）。
//! - 模型 id 归一：清单条目 `name` 带 `models/` 前缀，存进配置后回填
//!   不能拼出 `models/models/...`，统一剥前缀。

use serde_json::{Value, json};

use zhuye_llm::{FreeModelRules, ModelInfo};

use super::error::CommandError;
use super::model_catalog::ProviderModelInfo;
use super::models::{TEST_MAX_TOKENS, TEST_PROMPT};

/// 官方 Gemini 端点（`base_url` 留空时兜底，与引擎默认一致）。
pub(crate) const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com";
/// 默认 API 版本段（base 未带版本段时追加）。
const DEFAULT_API_VERSION: &str = "v1beta";

/// 是否官方端点：空 base（= 默认端点）或包含官方域名。
/// 第三方 Gemini 兼容网关（自定义 base_url）返回 false。
pub(crate) fn is_official_base(base_url: &str) -> bool {
    let base = base_url.trim_end_matches('/');
    base.is_empty() || base.contains("generativelanguage.googleapis.com")
}

/// 归一模型 id：剥 `models/` 前缀（清单条目 name 带前缀，配置里写裸 id）。
pub(crate) fn normalize_model_id(model: &str) -> &str {
    model.strip_prefix("models/").unwrap_or(model)
}

/// 拼 Gemini 端点 URL：`path` 以 `/` 开头（如 `/models`、
/// `/models/{model}:generateContent`）。base 无版本段时补默认版本段，
/// 已有版本段直接接 path。
pub(crate) fn endpoint_url(base_url: &str, path: &str) -> String {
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

/// 模型清单 URL（`GET {base}/{version}/models`）。
pub(crate) fn models_url(base_url: &str) -> String {
    endpoint_url(base_url, "/models")
}

/// 连通性测试 URL（`POST {base}/{version}/models/{model}:generateContent`，
/// 非流式 —— 测试只需要一条短回复，不值得拉 SSE）。
pub(crate) fn chat_test_url(base_url: &str, model: &str) -> String {
    endpoint_url(
        base_url,
        &format!("/models/{}:generateContent", normalize_model_id(model)),
    )
}

/// 按官方/第三方施加鉴权头（空 key 不发头，见模块 doc）。
pub(crate) fn apply_auth(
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

/// 测试请求体：`generateContent` 单轮，`generationConfig.maxOutputTokens`
/// 压到 32 —— 只验证鉴权/网络/响应解析链路，不携带 system 与 tools。
pub(crate) fn chat_test_body() -> Value {
    json!({
        "contents": [{ "role": "user", "parts": [{ "text": TEST_PROMPT }] }],
        "generationConfig": { "maxOutputTokens": TEST_MAX_TOKENS },
    })
}

/// 从已解析的 `generateContent` 响应提取文本回复：
/// `candidates[0].content.parts[*]` 的 text 块拼接（缺字段/空 candidates
/// → 空串而非报错，与 openai 分支容错口径一致）。外层 JSON 解析由
/// 调用方（models.rs 统一入口）完成，这里只做 google 形态投影。
pub(crate) fn parse_json_chat_reply(v: &Value) -> Result<String, CommandError> {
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

/// 解析 Gemini `/models` 清单：外层是 `{ models: [...] }`（不是 OpenAI 的
/// `{ data: [...] }`），条目 `name` 带 `models/` 前缀、`displayName` 是
/// 展示名、`inputTokenLimit` / `outputTokenLimit` 是窗口。清单里混着
/// embedding / TTS 等不可对话条目 —— `supportedGenerationMethods` 存在且
/// 不含 `generateContent` 的跳过，不作为对话模型提供。
pub(crate) fn parse_models(
    body: &[u8],
    rules: &FreeModelRules,
) -> Result<Vec<ProviderModelInfo>, CommandError> {
    let v: Value = serde_json::from_slice(body).map_err(|e| CommandError {
        msg: format!("failed to parse models response: {e}"),
    })?;
    let data = v
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or_else(|| CommandError {
            msg: "models response missing 'models' array".into(),
        })?;
    let mut out = Vec::with_capacity(data.len());
    for item in data {
        let Some(raw_name) = item.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        // 仅列可对话模型：方法列表存在且不含 generateContent → 跳过。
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
        // 免费判定:引擎侧 Google 端点无免 Key 形态,不做厂商显式标记
        // 提取,交给 `FreeModelRules` 按规则判(与 openai 分支同思路)。
        let catalog_entry = ModelInfo {
            id: id.clone(),
            context_window,
            is_free: None,
            efforts: None,
            owned_by: Some("google".to_string()),
            supports_vision: None,
            max_output_tokens,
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
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 端点url补默认版本段与官方兜底() {
        // 空 base = 官方端点 + 默认版本段。
        assert_eq!(
            models_url(""),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        // 已带版本段直接接 path,不重复追加。
        assert_eq!(
            models_url("https://generativelanguage.googleapis.com/v1beta"),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
        assert_eq!(
            models_url("https://proxy.test/gemini/v1alpha/"),
            "https://proxy.test/gemini/v1alpha/models"
        );
        // 非官方 base 无版本段 → 补默认版本段。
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
        // 清单回填的 name 带前缀 → 归一,不拼出 models/models/...。
        assert_eq!(
            chat_test_url("https://proxy.test", "models/gemini-2.5-flash"),
            "https://proxy.test/v1beta/models/gemini-2.5-flash:generateContent"
        );
    }

    #[test]
    fn 鉴权官方走goog头第三方走bearer() {
        // 官方(空 base = 默认端点)→ x-goog-api-key。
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
        // 第三方网关 → Bearer。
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
        // 空 key 一律不发头。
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

        // 空 candidates / 缺字段 → 空串而非报错。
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
                    // embedding 模型 → 跳过
                    "name": "models/text-embedding-004",
                    "supportedGenerationMethods": ["embedContent"]
                },
                {
                    // 无方法列表字段 → 保留(旧网关可能不回传)
                    "name": "models/gemini-flash-latest",
                    "displayName": "Gemini Flash"
                },
                {
                    // 缺 name → 跳过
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
