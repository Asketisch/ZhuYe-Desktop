//! `presets` 与 `catalog_store` 的纯逻辑单元测试。

use zhuye_config::{CredentialConfig, ModelGroupSection, ZhuyeConfig};

use super::catalog_store::{
    ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderUiMeta, collect_chat_model_targets,
    format_window_badge,
};
use super::presets::{
    ApiFormat, PresetCategory, PresetRegion, find_preset, find_preset_family, infer_icon_key,
    is_zhipu_group, next_unique_group_id, provider_preset_families, provider_presets,
    resolve_preset_context, smart_model_defaults,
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
    // 智谱 10 项：Coding Plan / 标准 API × 国内 / 海外 × Chat / Anthropic（Coding Plan 另有 Responses）
    assert_eq!(zhipu.len(), 10);
    assert_eq!(other.len(), 63);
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

#[test]
fn preset_families_aggregate_all_variants_and_resolve_legacy_configs() {
    let families = provider_preset_families();
    assert_eq!(
        families.len(),
        18,
        "应聚合为 1 个自定义 + 17 个品牌共 18 项"
    );
    assert!(families[0].is_custom);

    // 所有非自定义变体必须完整归属到某个有效家族，且不丢失任何历史 preset_id
    for preset in provider_presets().iter().filter(|p| !p.is_custom) {
        let fam = find_preset_family(preset.family_id).expect("每个变体都应有对应家族");
        assert!(!fam.is_custom);
    }

    // 智谱家族涵盖国内 BigModel（2 方案）与海外 Z.ai（2 方案）
    let zhipu = find_preset_family("zhipu").unwrap();
    assert_eq!(
        zhipu.regions(),
        vec![PresetRegion::Domestic, PresetRegion::Overseas]
    );
    assert_eq!(zhipu.plans_for(Some(PresetRegion::Domestic)).len(), 2);
    assert_eq!(zhipu.plans_for(Some(PresetRegion::Overseas)).len(), 2);

    // 阿里云百炼国内 3 方案、海外 1 方案
    let bailian = find_preset_family("bailian").unwrap();
    assert_eq!(bailian.plans_for(Some(PresetRegion::Domestic)).len(), 3);
    assert_eq!(bailian.plans_for(Some(PresetRegion::Overseas)).len(), 1);

    // OpenCode 聚合 Go / Zen 2 个方案（协议差异由 API 格式联动承担）
    let opencode = find_preset_family("opencode").unwrap();
    assert!(opencode.regions().is_empty());
    assert_eq!(opencode.plans_for(None).len(), 2);

    // 无 preset_id 的存量配置通过 Base URL + ApiFormat 自动反推品牌上下文
    let legacy_opencode = ModelGroupSection {
        id: "my-oc".into(),
        endpoint: "anthropic".into(),
        base_url: Some("https://opencode.ai/inference/go/anthropic/".into()),
        ..Default::default()
    };
    let ctx =
        resolve_preset_context(&legacy_opencode, None).expect("应能反推 OpenCode Go Anthropic");
    assert_eq!(ctx.family.id, "opencode");
    assert_eq!(ctx.active_variant.id, "opencode-go-anthropic");

    // `zhipu` 家族与 `zai` 均判定为智谱分组
    let zai_group = ModelGroupSection {
        id: "zhipu".into(),
        base_url: Some("https://api.z.ai/api/paas/v4".into()),
        ..Default::default()
    };
    assert!(is_zhipu_group(&zai_group, Some("zai")));
    assert!(is_zhipu_group(&zai_group, Some("zhipu")));
}
