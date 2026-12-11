//! 供应商预设家族创建与详情变体（区域/方案/协议）联动编辑逻辑。

use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;

use super::super::catalog_store::{ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderUiMeta};
use super::super::presets::{
    ApiFormat, ProviderPreset, find_preset, find_preset_family, is_family_default_label,
    next_unique_group_id, resolve_preset_context,
};
use super::CreatedProvider;

fn build_default_models(default_models: &[&str]) -> Vec<ConfiguredModelEntry> {
    default_models
        .iter()
        .map(|id| ConfiguredModelEntry::from_model_id(*id, true))
        .collect()
}

/// 判定当前模型列表是否仍保持原预设默认模型且未被用户改配（不受目录快照版本刷新影响）。
fn models_match_preset_defaults(models: &[ConfiguredModelEntry], default_ids: &[&str]) -> bool {
    models.len() == default_ids.len()
        && models.iter().zip(default_ids.iter()).all(|(m, expected)| {
            m.id == *expected
                && m.enabled
                && m.smart_config
                && !m.input.video
                && !m.input.pdf
                && !m.capabilities.structured_output
                && !m.capabilities.web_search
                && !m.capabilities.system_in_conversation
                && m.effort_param_mapping.is_empty()
        })
}

fn insert_provider_from_preset(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    id_seed: &str,
    preset: &'static ProviderPreset,
    zh_cn: bool,
) -> CreatedProvider {
    let new_id = next_unique_group_id(id_seed, &cfg.model_group);
    let label = if preset.is_custom {
        new_id.clone()
    } else {
        preset.display_name(zh_cn).to_string()
    };
    let (endpoint, responses_api) = preset.default_format.to_endpoint_and_responses();
    let models = build_default_models(preset.default_models);
    let default_model = models.first().map(|m| m.id.clone());

    cfg.model_group.push(ModelGroupSection {
        id: new_id.clone(),
        label: Some(label),
        endpoint: endpoint.to_string(),
        base_url: (!preset.default_base_url.is_empty())
            .then(|| preset.default_base_url.to_string()),
        api_key: None,
        model: default_model,
        responses_api,
        ..Default::default()
    });
    if cfg.active.group.is_none() {
        cfg.active.group = Some(new_id.clone());
    }
    catalog.providers.insert(
        new_id.clone(),
        ProviderUiMeta {
            enabled: true,
            preset_id: (!preset.is_custom).then(|| preset.id.to_string()),
            icon_key: Some(preset.icon_key.to_string()),
            models,
        },
    );
    CreatedProvider {
        id: new_id,
        is_custom: preset.is_custom,
    }
}

/// 按具体变体预设 ID 创建新供应商配置组及 UI 侧车元数据。
pub fn add_provider_from_preset(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    preset_id: &str,
    zh_cn: bool,
) -> Option<CreatedProvider> {
    let preset = find_preset(preset_id)?;
    Some(insert_provider_from_preset(
        cfg, catalog, preset.id, preset, zh_cn,
    ))
}

/// 按聚合品牌家族 ID 创建新供应商配置组（以家族 ID 为组 ID 种子，按语言选默认变体）。
pub fn add_provider_from_family(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    family_id: &str,
    zh_cn: bool,
) -> Option<CreatedProvider> {
    let family = find_preset_family(family_id)?;
    let variant = find_preset(family.default_variant_id(zh_cn))?;
    Some(insert_provider_from_preset(
        cfg, catalog, family.id, variant, zh_cn,
    ))
}

/// 在详情页切换当前供应商所属品牌家族的变体（国内/海外、套餐方案或节点）。
///
/// 会保护用户已自定义的展示名称、已编辑/拉取的模型列表与全部凭据字段。
pub fn apply_preset_variant(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    gid: &str,
    target_variant_id: &str,
    zh_cn: bool,
) -> bool {
    let Some(target) = find_preset(target_variant_id).filter(|p| !p.is_custom) else {
        return false;
    };
    let prev_preset_id = catalog.providers.get(gid).and_then(|m| m.preset_id.clone());
    let prev_variant = cfg
        .model_group
        .iter()
        .find(|g| g.id == gid)
        .and_then(|g| resolve_preset_context(g, prev_preset_id.as_deref()))
        .map(|ctx| ctx.active_variant);

    let Some(group) = cfg.model_group.iter_mut().find(|g| g.id == gid) else {
        return false;
    };

    let (endpoint, responses_api) = target.default_format.to_endpoint_and_responses();
    group.base_url =
        (!target.default_base_url.is_empty()).then(|| target.default_base_url.to_string());
    group.endpoint = endpoint.to_string();
    group.responses_api = responses_api;

    let label_is_default = group.label.as_deref().is_none_or(|raw| {
        let trimmed = raw.trim();
        trimmed.is_empty() || trimmed == gid || is_family_default_label(target.family_id, trimmed)
    });
    if label_is_default {
        group.label = Some(target.display_name(zh_cn).to_string());
    }

    let meta = catalog.providers.entry(gid.to_string()).or_default();
    let models_unmodified = meta.models.is_empty()
        || prev_variant
            .is_some_and(|pv| models_match_preset_defaults(&meta.models, pv.default_models));
    if models_unmodified {
        meta.models = build_default_models(target.default_models);
        group.model = meta.models.first().map(|m| m.id.clone());
    }
    meta.preset_id = Some(target.id.to_string());
    meta.icon_key = Some(target.icon_key.to_string());
    true
}

/// 切换 `API 格式` 下拉框时，若当前组仍使用该品牌官方端点，则自动同步匹配协议的变体 URL。
///
/// 若当前已填写自定义代理 URL 或无同套餐对应协议变体，返回 `None`，不覆盖用户输入。
pub fn sync_format_variant_if_official(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    gid: &str,
    next_format: ApiFormat,
    zh_cn: bool,
) -> Option<bool> {
    let group = cfg.model_group.iter().find(|g| g.id == gid)?;
    let preset_id = catalog
        .providers
        .get(gid)
        .and_then(|m| m.preset_id.as_deref());
    let ctx = resolve_preset_context(group, preset_id)?;

    let current_url = group.base_url.as_deref().map(str::trim).unwrap_or("");
    if !current_url.is_empty() && !ctx.family.has_official_base_url(current_url) {
        return None;
    }

    let target = ctx.family.pick_variant_for_plan(
        ctx.active_region,
        ctx.active_variant.plan_id,
        next_format,
    )?;
    if target.default_format != next_format || target.id == ctx.active_variant.id {
        return None;
    }
    Some(apply_preset_variant(cfg, catalog, gid, target.id, zh_cn))
}
