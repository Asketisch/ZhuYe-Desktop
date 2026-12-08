//! `services::models::editor` 无头配置与模型目录编辑领域测试。

use zhuye_config::ZhuyeConfig;

use super::catalog::ProviderModelInfo;
use super::catalog_store::{ConfiguredModelEntry, ModelProvidersUiCatalog};
use super::editor::*;
use super::presets::ApiFormat;

#[test]
fn preset_rename_and_delete_cascade_active_group_and_catalog() {
    let mut cfg = ZhuyeConfig::default();
    let mut catalog = ModelProvidersUiCatalog::default();

    let created = add_provider_from_preset(&mut cfg, &mut catalog, "openai", true).unwrap();
    assert_eq!(cfg.active.group.as_deref(), Some(created.id.as_str()));
    assert!(catalog.providers.contains_key(&created.id));

    let renamed = update_provider_fields(
        &mut cfg,
        &mut catalog,
        &created.id,
        ProviderFieldsPatch {
            new_id: "openai-work".into(),
            format: ApiFormat::OpenAiResponses,
            label: Some("Work OpenAI".into()),
            base_url: None,
            api_key: Some("sk-work".into()),
            auto_compact: Some(0.8),
        },
    )
    .expect("rename succeeds");
    assert_eq!(renamed, "openai-work");
    assert_eq!(cfg.active.group.as_deref(), Some("openai-work"));
    assert!(!catalog.providers.contains_key(&created.id));
    assert!(catalog.providers.contains_key("openai-work"));

    let err = update_provider_fields(
        &mut cfg,
        &mut catalog,
        "openai-work",
        ProviderFieldsPatch {
            new_id: "   ".into(),
            format: ApiFormat::OpenAiChat,
            label: None,
            base_url: None,
            api_key: None,
            auto_compact: None,
        },
    )
    .unwrap_err();
    assert_eq!(err, ProviderFieldsError::InvalidId);

    assert!(delete_provider(&mut cfg, &mut catalog, "openai-work").is_none());
    assert!(cfg.active.group.is_none());
    assert!(!catalog.providers.contains_key("openai-work"));
}

#[test]
fn merge_fetched_models_backfills_metadata_without_overwriting_existing() {
    let mut catalog = ModelProvidersUiCatalog::default();
    upsert_model_entry(
        &mut catalog,
        "g1",
        None,
        ConfiguredModelEntry::from_model_id("m-existing", false),
    );

    let stats = merge_fetched_models(
        &mut catalog,
        "g1",
        vec![
            ProviderModelInfo {
                id: "m-existing".into(),
                context_window: Some(999),
                ..Default::default()
            },
            ProviderModelInfo {
                id: "m-new".into(),
                context_window: Some(200_000),
                max_output_tokens: Some(16_384),
                supports_vision: Some(true),
                effort_levels: Some(vec!["low".into(), "high".into()]),
                ..Default::default()
            },
        ],
    );
    assert_eq!(stats.total, 2);
    assert_eq!(stats.added, 1);
    let models = &catalog.providers["g1"].models;
    assert_eq!(models[0].context_window, None, "已存在条目保持原配置不覆盖");
    assert_eq!(models[1].id, "m-new");
    assert_eq!(models[1].context_window, Some(200_000));
    assert!(models[1].input.image);
    assert_eq!(models[1].effort_levels, vec!["low", "high"]);
}

#[test]
fn apply_routing_policy_validates_bounds_and_writes_sections() {
    let mut cfg = ZhuyeConfig::default();
    let bad = apply_routing_policy(
        &mut cfg,
        RoutingPolicyPatch {
            hysteresis_raw: "0".into(),
            max_attempts_raw: "".into(),
            tier_cheap: None,
            tier_standard: None,
            tier_flagship: None,
            eff_low: None,
            eff_medium: None,
            eff_high: None,
            eff_xhigh: None,
            eff_max: None,
            eff_ultra: None,
            fallbacks_raw: "".into(),
        },
    );
    assert_eq!(bad, Err(RoutingPolicyError::InvalidHysteresis));

    apply_routing_policy(
        &mut cfg,
        RoutingPolicyPatch {
            hysteresis_raw: "4".into(),
            max_attempts_raw: "12".into(),
            tier_cheap: Some("openai/gpt-4o-mini".into()),
            tier_standard: None,
            tier_flagship: Some("anthropic/claude-opus-4".into()),
            eff_low: None,
            eff_medium: None,
            eff_high: Some("anthropic/claude-sonnet-4".into()),
            eff_xhigh: None,
            eff_max: None,
            eff_ultra: None,
            fallbacks_raw: "openai/gpt-4o, gemini/pro".into(),
        },
    )
    .expect("valid policy");
    assert_eq!(parsed_model_routing_cfg(&cfg).hysteresis, 4);
    let routing = cfg.routing.as_ref().unwrap();
    assert_eq!(routing.max_attempts, Some(12));
    assert_eq!(routing.main.fallbacks, vec!["openai/gpt-4o", "gemini/pro"]);
    assert_eq!(
        routing.main.complexity.as_ref().unwrap().high.as_deref(),
        Some("anthropic/claude-sonnet-4")
    );
}

#[test]
fn add_from_family_and_variant_switch_respects_user_customizations() {
    let mut cfg = ZhuyeConfig::default();
    let mut catalog = ModelProvidersUiCatalog::default();

    // 1. 通过家族卡创建智谱（中文默认 BigModel Coding Plan），并填写 API Key
    let created = add_provider_from_family(&mut cfg, &mut catalog, "zhipu", true).unwrap();
    assert_eq!(created.id, "zhipu");
    assert_eq!(
        catalog.providers["zhipu"].preset_id.as_deref(),
        Some("bigmodel-coding")
    );
    assert_eq!(
        catalog.providers["zhipu"].icon_key.as_deref(),
        Some("zhipu")
    );
    cfg.model_group[0].api_key = Some("sk-keep-me".into());

    // 2. 切到海外 Z.ai Coding Plan：未自定义标签与模型时随新变体自动更新，API Key 保留
    assert!(apply_preset_variant(
        &mut cfg,
        &mut catalog,
        "zhipu",
        "zai-coding",
        true
    ));
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://api.z.ai/api/coding/paas/v4")
    );
    assert_eq!(
        cfg.model_group[0].label.as_deref(),
        Some("Z.ai Coding Plan")
    );
    assert_eq!(cfg.model_group[0].api_key.as_deref(), Some("sk-keep-me"));
    assert_eq!(catalog.providers["zhipu"].icon_key.as_deref(), Some("zai"));
    assert_eq!(catalog.providers["zhipu"].models.len(), 1);

    // 3. 一旦用户自定义了展示名和模型列表，再次切换变体绝不覆写
    cfg.model_group[0].label = Some("我的工作智谱".into());
    upsert_model_entry(
        &mut catalog,
        "zhipu",
        None,
        ConfiguredModelEntry::from_model_id("glm-custom-1", false),
    );
    assert!(apply_preset_variant(
        &mut cfg,
        &mut catalog,
        "zhipu",
        "bigmodel",
        true
    ));
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://open.bigmodel.cn/api/paas/v4")
    );
    assert_eq!(cfg.model_group[0].label.as_deref(), Some("我的工作智谱"));
    assert_eq!(catalog.providers["zhipu"].models.len(), 2);
}

#[test]
fn opencode_format_switch_syncs_official_url_and_preserves_custom_proxy() {
    let mut cfg = ZhuyeConfig::default();
    let mut catalog = ModelProvidersUiCatalog::default();

    let created = add_provider_from_family(&mut cfg, &mut catalog, "opencode", true).unwrap();
    assert_eq!(created.id, "opencode");
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://opencode.ai/inference/go/openai/v1")
    );

    // 官方前缀下切换为 Anthropic Messages -> 自动联动切换为 /inference/go/anthropic
    assert_eq!(
        sync_format_variant_if_official(
            &mut cfg,
            &mut catalog,
            "opencode",
            ApiFormat::AnthropicMessages,
            true
        ),
        Some(true)
    );
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://opencode.ai/inference/go/anthropic")
    );
    assert_eq!(cfg.model_group[0].endpoint, "anthropic");

    // 切到 Zen 方案同时应能再切回 OpenAI Chat Completions
    assert!(apply_preset_variant(
        &mut cfg,
        &mut catalog,
        "opencode",
        "opencode-zen-anthropic",
        true
    ));
    assert_eq!(
        sync_format_variant_if_official(
            &mut cfg,
            &mut catalog,
            "opencode",
            ApiFormat::OpenAiChat,
            true
        ),
        Some(true)
    );
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://opencode.ai/inference/openai/v1")
    );
    assert!(!cfg.model_group[0].responses_api);

    // 用户填写自定义代理后，切换协议绝不覆盖其 Base URL
    cfg.model_group[0].base_url = Some("https://my-gateway.internal/v1".into());
    assert_eq!(
        sync_format_variant_if_official(
            &mut cfg,
            &mut catalog,
            "opencode",
            ApiFormat::AnthropicMessages,
            true
        ),
        None
    );
    assert_eq!(
        cfg.model_group[0].base_url.as_deref(),
        Some("https://my-gateway.internal/v1")
    );
}

#[test]
fn routing_strategy_intent_and_tos_avoid_helpers_mutate_config() {
    let mut cfg = ZhuyeConfig::default();
    set_routing_strategy(&mut cfg, zhuye_llm::RoutingStrategy::ExpiryFirst);
    set_routing_intent_routing(&mut cfg, true);
    set_model_discovery_tos_avoid(&mut cfg, true);

    let routing = cfg.routing.as_ref().expect("routing section created");
    assert_eq!(routing.strategy, zhuye_llm::RoutingStrategy::ExpiryFirst);
    assert!(routing.intent_routing);
    assert!(
        cfg.model_discovery.as_ref().is_some_and(|md| md.tos_avoid),
        "tos_avoid 应写入 [model_discovery].tos_avoid"
    );
}
