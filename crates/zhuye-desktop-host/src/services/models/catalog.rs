//! Provider 模型清单 —— 条目解析、免费判定与 models.dev 目录补缺。

use serde::Serialize;
use serde_json::Value;
use zhuye_llm::{FreeModelRules, ModelInfo};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 单个模型条目。
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ProviderModelInfo {
    pub id: String,
    pub display_name: String,
    pub supports_vision: Option<bool>,
    pub is_free: Option<bool>,
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub supports_reasoning: Option<bool>,
    pub effort_levels: Option<Vec<String>>,
    /// 当 `is_free == Some(true)` 时，是否属于服务条款含训练/审计风险的免费池。
    pub tos_sensitive: Option<bool>,
}

/// 模型列表 + 查询端口。
#[derive(Debug, Clone, Serialize)]
pub struct ProviderModelsResult {
    pub endpoint: String,
    pub models: Vec<ProviderModelInfo>,
}

pub(super) fn free_model_rules(agent: &MinimalAgent) -> FreeModelRules {
    agent.read_cfg(|cfg| cfg.model_discovery.clone().unwrap_or_default().rules())
}

pub(super) fn detect_vision(item: &Value) -> Option<bool> {
    let modalities = item
        .get("architecture")
        .and_then(|a| a.get("input_modalities"))
        .or_else(|| item.get("input_modalities"))?
        .as_array()?;
    Some(
        modalities
            .iter()
            .filter_map(|v| v.as_str())
            .any(|s| s.eq_ignore_ascii_case("image")),
    )
}

fn extract_context_window(item: &Value) -> Option<u32> {
    let candidates = [
        item.get("context_window"),
        item.get("context_length"),
        item.get("top_provider")
            .and_then(|tp| tp.get("context_length")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(v) = candidate.as_u64()
            && v > 0
            && v <= u32::MAX as u64
        {
            return Some(v as u32);
        }
    }
    None
}

fn extract_max_output_tokens(item: &Value) -> Option<u32> {
    let candidates = [
        item.get("max_output_tokens"),
        item.get("top_provider")
            .and_then(|tp| tp.get("max_completion_tokens")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(v) = candidate.as_u64()
            && v > 0
            && v <= u32::MAX as u64
        {
            return Some(v as u32);
        }
    }
    None
}

fn extract_is_free(item: &Value) -> Option<bool> {
    if let Some(flag) = item.get("isFree").and_then(Value::as_bool) {
        return Some(flag);
    }
    let pricing = item.get("pricing")?.as_object()?;
    if pricing.is_empty() {
        return None;
    }
    let all_zero = pricing.values().all(|v| match v {
        Value::Number(n) => n.as_f64().is_some_and(|f| f == 0.0),
        Value::String(s) => s == "0" || s.is_empty(),
        _ => false,
    });
    if all_zero { Some(true) } else { None }
}

pub(super) fn parse_models_response(
    endpoint: &str,
    body: &[u8],
    rules: &FreeModelRules,
) -> HostResult<Vec<ProviderModelInfo>> {
    if endpoint == "google" {
        return super::google::parse_models(body, rules);
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| HostError {
        msg: format!("failed to parse models response: {e}"),
    })?;
    let data = v
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| HostError {
            msg: "models response missing 'data' array".into(),
        })?;
    let mut out = Vec::with_capacity(data.len());
    for item in data {
        let Some(id) = item.get("id").and_then(|i| i.as_str()) else {
            continue;
        };
        let display_name = item
            .get("display_name")
            .and_then(|d| d.as_str())
            .unwrap_or(id);
        let is_free = extract_is_free(item);
        let free_tier = if is_free == Some(true) {
            Some(zhuye_llm::free_tier_hint(id))
        } else {
            None
        };
        let tos_sensitive = free_tier.as_ref().map(|f| f.tos_sensitive);
        let catalog_entry = ModelInfo {
            id: id.to_string(),
            context_window: extract_context_window(item),
            is_free,
            efforts: None,
            owned_by: item
                .get("owned_by")
                .and_then(|o| o.as_str())
                .map(str::to_string),
            supports_vision: None,
            max_output_tokens: None,
            free_tier,
        };
        out.push(ProviderModelInfo {
            id: id.to_string(),
            display_name: display_name.to_string(),
            supports_vision: if endpoint == "openai" {
                detect_vision(item)
            } else {
                None
            },
            is_free: rules.classify(&catalog_entry),
            context_window: catalog_entry.context_window,
            max_output_tokens: extract_max_output_tokens(item),
            supports_reasoning: None,
            effort_levels: None,
            tos_sensitive,
        });
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.id.clone()));
    Ok(out)
}

pub(super) fn enrich_with_catalog(models: &mut [ProviderModelInfo]) {
    for m in models.iter_mut() {
        let abilities = zhuye_llm::abilities_for(&m.id);
        if m.supports_vision.is_none() {
            m.supports_vision = abilities.supports_vision;
        }
        if m.context_window.is_none() {
            m.context_window = abilities.context_window;
        }
        if m.max_output_tokens.is_none() {
            m.max_output_tokens = abilities.max_output_tokens;
        }
        if m.supports_reasoning.is_none() {
            m.supports_reasoning = abilities.supports_reasoning;
        }
        if m.effort_levels.is_none() {
            m.effort_levels = abilities.effort_levels.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_classifies_free_models() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "id": "vendor-free-model", "isFree": true },
                { "id": "some-model-free" },
                { "id": "union-alpha" },
                { "id": "paid-but-free-looking-free", "isFree": false },
                { "id": "gpt-4o" }
            ]
        }))
        .unwrap();
        let models = parse_models_response("openai", &body, &FreeModelRules::default()).unwrap();
        let free = |id: &str| {
            models
                .iter()
                .find(|m| m.id == id)
                .expect("model present")
                .is_free
        };
        assert_eq!(free("vendor-free-model"), Some(true), "厂商显式标记优先");
        assert_eq!(free("some-model-free"), Some(true), "id 模式命中");
        assert_eq!(free("union-alpha"), Some(true), "白名单例外命中");
        assert_eq!(
            free("paid-but-free-looking-free"),
            Some(false),
            "厂商显式标记不免费 → 规则不覆盖"
        );
        assert_eq!(free("gpt-4o"), None, "都没命中 → 未知,不能断言免费");
    }

    #[test]
    fn parse_detects_zero_pricing_as_free() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "id": "zero-priced", "pricing": { "prompt": "0", "completion": "0" } },
                { "id": "paid", "pricing": { "prompt": "0.000003", "completion": "0.00001" } }
            ]
        }))
        .unwrap();
        let models = parse_models_response("openai", &body, &FreeModelRules::default()).unwrap();
        assert_eq!(models[0].is_free, Some(true));
        assert_eq!(models[1].is_free, None);
    }

    #[test]
    fn parse_uses_custom_free_rules() {
        let body = serde_json::to_vec(&json!({ "data": [{ "id": "my-model" }] })).unwrap();
        let rules = FreeModelRules::new(vec!["my-model".into()], vec![]);
        let models = parse_models_response("openai", &body, &rules).unwrap();
        assert_eq!(models[0].is_free, Some(true));
    }

    #[test]
    fn parse_openai_models_with_vision_hint() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "id": "gpt-4o", "object": "model",
                  "architecture": { "input_modalities": ["text", "image"] } },
                { "id": "o1", "object": "model",
                  "architecture": { "input_modalities": ["text"] } },
                { "id": "gpt-3.5-turbo", "object": "model" },
                { "id": "gpt-4o", "object": "model" }
            ]
        }))
        .unwrap();
        let models = parse_models_response("openai", &body, &FreeModelRules::default()).unwrap();
        assert_eq!(models.len(), 3, "重复 id 去重");
        assert_eq!(models[0].supports_vision, Some(true));
        assert_eq!(models[1].supports_vision, Some(false));
        assert_eq!(models[2].supports_vision, None, "无字段 → 用户自行判断");
        assert_eq!(models[0].display_name, "gpt-4o");
    }

    #[test]
    fn parse_anthropic_models_with_display_name() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "type": "model", "id": "claude-sonnet-4-5", "display_name": "Claude Sonnet 4.5" }
            ]
        }))
        .unwrap();
        let models = parse_models_response("anthropic", &body, &FreeModelRules::default()).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].display_name, "Claude Sonnet 4.5");
        assert_eq!(models[0].supports_vision, None);
    }

    #[test]
    fn parse_rejects_missing_data() {
        let body = serde_json::to_vec(&json!({ "error": { "message": "nope" } })).unwrap();
        assert!(parse_models_response("openai", &body, &FreeModelRules::default()).is_err());
    }

    #[test]
    fn parse_extracts_context_window() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "id": "a", "context_window": 200000 },
                { "id": "b", "context_length": 128000 },
                { "id": "c", "top_provider": { "context_length": 64000 } },
                { "id": "d" }
            ]
        }))
        .unwrap();
        let models = parse_models_response("openai", &body, &FreeModelRules::default()).unwrap();
        assert_eq!(models[0].context_window, Some(200000));
        assert_eq!(models[1].context_window, Some(128000));
        assert_eq!(models[2].context_window, Some(64000));
        assert_eq!(models[3].context_window, None);
    }

    #[test]
    fn parse_extracts_max_output_tokens() {
        let body = serde_json::to_vec(&json!({
            "data": [
                { "id": "a", "max_output_tokens": 16384 },
                { "id": "b", "top_provider": { "max_completion_tokens": 8192 } },
                { "id": "c" }
            ]
        }))
        .unwrap();
        let models = parse_models_response("openai", &body, &FreeModelRules::default()).unwrap();
        assert_eq!(models[0].max_output_tokens, Some(16384));
        assert_eq!(models[1].max_output_tokens, Some(8192));
        assert_eq!(models[2].max_output_tokens, None);
    }

    #[test]
    fn enrich_fills_gaps_from_catalog() {
        use zhuye_llm::{DevCatalog, ModelAbilities, with_test_catalog};
        let fixture = DevCatalog::from_entries([(
            "zzenrich-model".to_string(),
            ModelAbilities {
                context_window: Some(200_000),
                max_output_tokens: Some(32_768),
                supports_vision: Some(true),
                supports_reasoning: Some(true),
                effort_levels: None,
            },
        )]);
        with_test_catalog(fixture, || {
            let mut models = vec![
                ProviderModelInfo {
                    id: "zzenrich-model".into(),
                    display_name: "zzenrich-model".into(),
                    supports_vision: Some(false),
                    is_free: None,
                    context_window: Some(8_000),
                    max_output_tokens: None,
                    supports_reasoning: None,
                    effort_levels: None,
                    tos_sensitive: None,
                },
                ProviderModelInfo {
                    id: "zzenrich-other".into(),
                    display_name: "zzenrich-other".into(),
                    supports_vision: None,
                    is_free: None,
                    context_window: None,
                    max_output_tokens: None,
                    supports_reasoning: None,
                    effort_levels: None,
                    tos_sensitive: None,
                },
            ];
            enrich_with_catalog(&mut models);
            assert_eq!(models[0].context_window, Some(8_000), "live 窗口优先");
            assert_eq!(models[0].supports_vision, Some(false), "live 视觉优先");
            assert_eq!(models[0].max_output_tokens, Some(32_768), "目录补输出");
            assert_eq!(models[0].supports_reasoning, Some(true), "思考只来自目录");
            assert_eq!(models[1].supports_reasoning, None, "目录没有 → 未知");
        });
    }
}
