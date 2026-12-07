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
