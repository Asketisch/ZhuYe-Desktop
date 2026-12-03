//! `presets` 与 `catalog_store` 的纯逻辑单元测试。

use zhuye_config::{CredentialConfig, ModelGroupSection, ZhuyeConfig};

use super::catalog_store::{
    ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderUiMeta, collect_chat_model_targets,
    format_window_badge,
};
use super::presets::{
    ApiFormat, PresetCategory, find_preset, infer_icon_key, is_zhipu_group, next_unique_group_id,
    provider_presets, smart_model_defaults,
};

#[test]
fn presets_catalog_covers_zhipu_and_other_groups() {
    let presets = provider_presets();
    let zhipu: Vec<_> = presets
        .iter()
        .filter(|p| p.category == PresetCategory::Zhipu)
        .collect();
    let other: Vec<_> = presets
        .iter()
        .filter(|p| p.category == PresetCategory::Other)
        .collect();
    assert_eq!(zhipu.len(), 4);
    assert_eq!(other.len(), 31);
    assert!(other[0].is_custom);
    assert_eq!(
        find_preset("minimax-m-cn").map(|p| p.default_base_url),
        Some("https://api.minimax.cn/anthropic")
    );
    assert_eq!(
        find_preset("openai").map(|p| p.default_format),
        Some(ApiFormat::OpenAiResponses)
    );
}

#[test]
fn api_format_roundtrips_with_model_group_fields() {
    for fmt in ApiFormat::ALL {
        let (ep, resp) = fmt.to_endpoint_and_responses();
        assert_eq!(ApiFormat::from_group(ep, resp), fmt);
    }
}

#[test]
fn smart_defaults_populate_known_model() {
    zhuye_llm::with_snapshot_catalog(|| {
        let smart = smart_model_defaults("gpt-4o");
        assert!(smart.context_window.is_some());
        assert!(smart.supports_vision);
    });
}

#[test]
fn catalog_reconciles_and_syncs_context_windows_and_chat_targets() {
    let mut cfg = ZhuyeConfig::default();
    cfg.model_group.push(ModelGroupSection {
        id: "minimax".into(),
        label: Some("Minimax".into()),
        endpoint: "anthropic".into(),
        base_url: Some("https://api.minimax.cn/anthropic".into()),
        model: Some("MiniMax-M3".into()),
        credentials: vec![CredentialConfig {
            label: "plan".into(),
            model: Some("MiniMax-M3.1-Flash".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    cfg.model_group.push(ModelGroupSection {
        id: "bigmodel".into(),
        label: Some("BigModel".into()),
        endpoint: "openai".into(),
        base_url: Some("https://open.bigmodel.cn/api/paas/v4".into()),
        model: Some("glm-4.7".into()),
        ..Default::default()
    });

    assert!(is_zhipu_group(&cfg.model_group[1], None));
    assert!(!is_zhipu_group(&cfg.model_group[0], None));
    assert_eq!(infer_icon_key("minimax", None, None, None), "minimax");

    let mut catalog = ModelProvidersUiCatalog::default();
    assert!(catalog.reconcile_with_config(&cfg));

    // 为 MiniMax 设置自定义窗口并禁用 bigmodel 供应商
    let minimax_meta = catalog.providers.get_mut("minimax").unwrap();
    assert_eq!(minimax_meta.models.len(), 2);
    minimax_meta.models[0].context_window = Some(1_000_000);
    minimax_meta.models[0].input.image = true;
    minimax_meta.models[1].enabled = false;
    catalog.providers.get_mut("bigmodel").unwrap().enabled = false;

    catalog.sync_to_zhuye_config(&mut cfg);
    let cw = cfg
        .context_windows
        .as_ref()
        .expect("context_windows populated");
    assert_eq!(cw.lookup("MiniMax-M3"), Some(1_000_000));

    let targets = collect_chat_model_targets(&cfg, &catalog);
    // bigmodel 被禁用，minimax 仅启用 MiniMax-M3（另 credentials 上显式钉住的条目仍按 plan 保留）
    assert!(targets.iter().all(|t| t.group_id == "minimax"));
    assert!(
        targets
            .iter()
            .any(|t| t.model == "MiniMax-M3" && t.supports_vision)
    );
}

#[test]
fn catalog_persistence_and_group_id_dedup_work() {
    let dir = std::env::temp_dir().join(format!("zhuye-catalog-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("model-providers-ui.json");

    let mut cat = ModelProvidersUiCatalog::default();
    cat.providers.insert(
        "deepseek".into(),
        ProviderUiMeta {
            enabled: true,
            preset_id: Some("deepseek".into()),
            icon_key: Some("deepseek".into()),
            models: vec![ConfiguredModelEntry::from_model_id("deepseek-chat", false)],
        },
    );
    cat.save_to(&path).unwrap();
    let loaded = ModelProvidersUiCatalog::load_from(&path);
    assert_eq!(loaded, cat);
    let _ = std::fs::remove_dir_all(&dir);

    let existing = vec![ModelGroupSection {
        id: "openai".into(),
        ..Default::default()
    }];
    assert_eq!(next_unique_group_id("openai", &existing), "openai-2");
    assert_eq!(format_window_badge(Some(1_000_000)).as_deref(), Some("1M"));
    assert_eq!(format_window_badge(Some(128_000)).as_deref(), Some("128K"));
}
