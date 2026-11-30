//! 模型列表查询:对着 provider 的用量端口拉取可用模型。
//!
//! 三种接入端口(与 plans 的 provider 语义一致):
//! - `openai`   → `GET {base_url}/models`,`Authorization: Bearer <key>`
//! - `anthropic`→ `GET {base_url}/v1/models`,`x-api-key` + `anthropic-version`
//! - `google`   → `GET {base}/v1beta/models`,`x-goog-api-key`(官方)/
//!    `Bearer`(第三方网关)
//!
//! 线格式派发的纯逻辑(URL / 鉴权 / 测试请求与响应投影)在
//! `super::models_wire`;google(Gemini)专属细节在 `super::models_google`;
//! 条目解析与**免费判定**在 `super::model_catalog`(纯逻辑,可单测),
//! 解析后再经 models.dev 目录补缺空缺字段。本模块只负责命令层:发请求 /
//! 组装响应。不依赖实拉的**单模型能力查询**在
//! `super::model_abilities`(命令 `zhuye_lookup_model_abilities`)。

use serde::Serialize;
use std::time::Duration;

use futures::StreamExt;

use super::model_catalog::{
    ProviderModelsResult, enrich_with_catalog, free_model_rules, parse_models_response,
};
use super::models_wire::{
    apply_auth, build_chat_test_body, build_chat_test_url, build_models_url, parse_chat_test_reply,
};
use crate::commands::error::{CommandError, CommandResult};

/// 成功响应体上限。模型清单可能很长，但 20 MiB 已远超常规供应商；
/// 配置错误指向二进制 / 无限流时不能无界读入内存。
const MODELS_RESPONSE_MAX: u64 = 20 * 1024 * 1024;
/// 连通性测试只期待一条短回复。
const CHAT_TEST_RESPONSE_MAX: u64 = 1024 * 1024;

/// 测试消息:固定「你好」,max_tokens 压到 32 —— 只为验证鉴权/网络/响应
/// 解析链路,把 token 消耗压到最低。
pub(crate) const TEST_PROMPT: &str = "你好";
pub(crate) const TEST_MAX_TOKENS: u32 = 32;

/// 读响应体并在超出上限时报错；额外读 1 字节用于区分“恰好等于上限”。
async fn read_bounded_body(resp: reqwest::Response, limit: u64) -> Result<Vec<u8>, CommandError> {
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| CommandError {
            msg: format!("failed to read response: {error}"),
        })?;
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > limit {
            return Err(CommandError {
                msg: format!("response exceeds {limit} byte limit"),
            });
        }
    }
    Ok(bytes)
}

/// 拉取指定 base_url + api_key 下的可用模型列表。
///
/// 与 `zhuye_query_plan_quota` 同风格:鉴权失败 / HTTP 错误 / 解析失败
/// 报 `Err` 给前端展示;成功返回模型数组(可能为空)。
///
/// **空 `api_key` = 免 Key 端点**(免费模型池就是这种端点):不发
/// Authorization 头。此前这里直接报 `api_key is empty` —— 免 Key 的
/// OpenAI 兼容端点在 GUI 里**连模型清单都拿不到**,而引擎侧的清单发现
/// (走 provider client)却是支持的 —— 两侧口径不一致,用户被卡在「能跑
/// 但看不见有哪些模型」。
///
/// Anthropic / Google 协议没有免 Key 形态 → 仍要求 key。
///
/// 免费判定规则取自**当前生效的** `[model_discovery]` 段(内存快照,热重载
/// 后即生效)—— 与引擎跑 `model = "free"` 用的是同一套规则。
#[tauri::command]
pub async fn zhuye_list_provider_models(
    agent: tauri::State<'_, crate::state::MinimalAgent>,
    base_url: String,
    api_key: String,
    endpoint: String,
) -> CommandResult<ProviderModelsResult> {
    let key = api_key.trim();
    if key.is_empty() && endpoint != "openai" {
        return Err(CommandError {
            msg: "api_key is empty — Anthropic / Google 协议需要 key(OpenAI 兼容端点可留空表示免 Key)"
                .into(),
        });
    }
    let url = build_models_url(&base_url, &endpoint)?;
    let rules = free_model_rules(&agent);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| CommandError {
            msg: format!("http client: {e}"),
        })?;
    let mut req = client.get(&url);
    req = apply_auth(req, &endpoint, key, &base_url);
    let resp = req
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| CommandError {
            msg: format!("network error: {e}"),
        })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(CommandError {
            msg: format!("authentication failed (HTTP {status}) — check the API key"),
        });
    }
    if !status.is_success() {
        let body = read_bounded_body(resp, MODELS_RESPONSE_MAX)
            .await
            .unwrap_or_default();
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(CommandError {
            msg: format!("API error (HTTP {status}): {snippet}"),
        });
    }
    // 先读完整 body(读体失败 = 瞬时),再解析(解析失败 = 确定性)。
    let body = read_bounded_body(resp, MODELS_RESPONSE_MAX).await?;
    let mut models = parse_models_response(&endpoint, &body, &rules)?;
    // models.dev 目录补缺(live 披露优先;空目录 = 行为与补缺前一致)。
    enrich_with_catalog(&mut models);
    tracing::info!(endpoint = %endpoint, count = models.len(), "provider models listed");
    // 顺带后台刷新目录缓存(TTL 内立即返回;失败静默用旧数据)。
    // 不 await —— 刷新是 30s 超时的网络调用,不能拖住清单命令。
    tokio::spawn(async {
        if let Err(e) = zhuye_llm::refresh_if_stale().await {
            tracing::warn!("models.dev 目录刷新失败(继续用旧数据): {e}");
        }
    });
    Ok(ProviderModelsResult { endpoint, models })
}

// ── 连通性测试(发送测试文字) ─────────────────────────────────────

/// 发送测试文字的结果。
#[derive(Debug, Clone, Serialize)]
pub struct ProviderChatTestResult {
    /// 模型返回的文本(可能为空串)。
    pub reply: String,
}

/// 向 provider 发送一条「你好」测试消息,验证鉴权/网络/推理链路是否可用。
///
/// **刻意不带 system 提示词与 tools 定义** —— 避免把庞大系统提示词发给
/// 厂商造成无效消耗;`max_tokens` 压到 32。只测连通,不用于生产对话。
///
/// **空 `api_key` = 免 Key 端点**:不发 Authorization 头(与
/// `zhuye_list_provider_models` 同口径,也与 `zhuye-llm` 的 OpenAIClient
/// 一致)。Anthropic / Google 协议仍要求 key。
#[tauri::command]
pub async fn zhuye_test_provider_chat(
    base_url: String,
    api_key: String,
    endpoint: String,
    model: String,
) -> CommandResult<ProviderChatTestResult> {
    let key = api_key.trim();
    if key.is_empty() && endpoint != "openai" {
        return Err(CommandError {
            msg: "api_key is empty — Anthropic / Google 协议需要 key(OpenAI 兼容端点可留空表示免 Key)"
                .into(),
        });
    }
    if model.trim().is_empty() {
        return Err(CommandError {
            msg: "model is empty — fetch or enter a model first".into(),
        });
    }
    let url = build_chat_test_url(&base_url, &endpoint, model.trim())?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| CommandError {
            msg: format!("http client: {e}"),
        })?;
    let mut req = client
        .post(&url)
        .json(&build_chat_test_body(&endpoint, model.trim()));
    req = apply_auth(req, &endpoint, key, &base_url);
    let resp = req.send().await.map_err(|e| CommandError {
        msg: format!("network error: {e}"),
    })?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(CommandError {
            msg: format!("authentication failed (HTTP {status}) — check the API key"),
        });
    }
    if !status.is_success() {
        let body = read_bounded_body(resp, CHAT_TEST_RESPONSE_MAX)
            .await
            .unwrap_or_default();
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(CommandError {
            msg: format!("API error (HTTP {status}): {snippet}"),
        });
    }
    let body = read_bounded_body(resp, CHAT_TEST_RESPONSE_MAX).await?;
    let reply = parse_chat_test_reply(&endpoint, &body)?;
    tracing::info!(endpoint = %endpoint, reply_len = reply.len(), "provider chat test ok");
    Ok(ProviderChatTestResult { reply })
}
