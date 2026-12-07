//! 模型供应商目录与智能路由的无头配置编辑领域逻辑。
//!
//! 将原先散落在 GPUI 设置视图控制器中的纯配置/侧车变更、组标识校验、
//! 远端模型能力回填合并及路由参数校验收敛至此，使 UI 层只持有输入控件绑定与视图刷新。

use std::collections::HashSet;

use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_config::schema::RoutingSection;
use zhuye_config::schema::agent::ComplexityRoutes;

use super::catalog::ProviderModelInfo;
use super::catalog_store::{ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderUiMeta};
use super::presets::{ApiFormat, ProviderPromoSlot, find_preset, next_unique_group_id};
use crate::services::plugins::{ModelRoutingConfig, TierBindingsConfig, bundled_plugin_default_on};

/// 预设创建新供应商后的结果元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProvider {
    pub id: String,
    pub is_custom: bool,
}

/// 供应商基本配置表单更新补丁。
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderFieldsPatch {
    pub new_id: String,
    pub format: ApiFormat,
    pub label: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub auto_compact: Option<f64>,
}

/// 供应商字段校验与更新失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderFieldsError {
    InvalidId,
    DuplicateId(String),
    GroupMissing,
}

/// 远端模型清单合并统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeModelsStats {
    pub total: usize,
    pub added: usize,
}

/// 智能路由表单提交补丁。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingPolicyPatch {
    pub hysteresis_raw: String,
    pub max_attempts_raw: String,
    pub tier_cheap: Option<String>,
    pub tier_standard: Option<String>,
    pub tier_flagship: Option<String>,
    pub eff_low: Option<String>,
    pub eff_medium: Option<String>,
    pub eff_high: Option<String>,
    pub eff_xhigh: Option<String>,
    pub eff_max: Option<String>,
    pub eff_ultra: Option<String>,
    pub fallbacks_raw: String,
}

/// 智能路由表单参数校验错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingPolicyError {
    InvalidHysteresis,
    InvalidMaxAttempts,
}

impl RoutingPolicyError {
    /// 返回面向配置层的稳定英文校验提示。
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidHysteresis => "hysteresis must be an integer between 1 and 20",
            Self::InvalidMaxAttempts => "max_attempts must be a positive integer",
        }
    }
}

/// 按预设 ID 创建新供应商配置组及 UI 侧车元数据。
pub fn add_provider_from_preset(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    preset_id: &str,
    zh_cn: bool,
) -> Option<CreatedProvider> {
    let preset = find_preset(preset_id)?;
    let new_id = next_unique_group_id(preset.id, &cfg.model_group);
    let label = if preset.is_custom {
        new_id.clone()
    } else {
        preset.display_name(zh_cn).to_string()
    };
    let (endpoint, responses_api) = preset.default_format.to_endpoint_and_responses();
    let models: Vec<ConfiguredModelEntry> = preset
        .default_models
        .iter()
        .map(|id| ConfiguredModelEntry::from_model_id(*id, true))
        .collect();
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
    Some(CreatedProvider {
        id: new_id,
        is_custom: preset.is_custom,
    })
}

/// 应用推荐广告位配置至新建或当前供应商，并去重加入推荐默认模型。
pub fn apply_promo_slot(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    slot: &ProviderPromoSlot,
    selected_id: Option<&str>,
    create_new: bool,
) -> Option<String> {
    let target_gid = if create_new || selected_id.is_none() {
        let new_id = next_unique_group_id(&slot.id, &cfg.model_group);
        let (ep, resp) = slot.api_format.to_endpoint_and_responses();
        cfg.model_group.push(ModelGroupSection {
            id: new_id.clone(),
            label: Some(slot.title.clone()),
            endpoint: ep.to_string(),
            base_url: Some(slot.base_url.clone()),
            responses_api: resp,
            ..Default::default()
        });
        if cfg.active.group.is_none() {
            cfg.active.group = Some(new_id.clone());
        }
        catalog.providers.insert(
            new_id.clone(),
            ProviderUiMeta {
                enabled: true,
                preset_id: None,
                icon_key: (!slot.icon_key.trim().is_empty()).then(|| slot.icon_key.clone()),
                models: Vec::new(),
            },
        );
        new_id
    } else {
        selected_id?.to_string()
    };

    let meta = catalog.providers.entry(target_gid.clone()).or_default();
    for model_id in &slot.default_models {
        if !meta.models.iter().any(|m| m.id == *model_id) {
            meta.models
                .push(ConfiguredModelEntry::from_model_id(model_id, true));
        }
    }
    Some(target_gid)
}

/// 校验并应用供应商详情表单修改（含组 ID 重命名时 `[active].group` 与侧车键联动迁移）。
pub fn update_provider_fields(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    old_gid: &str,
    patch: ProviderFieldsPatch,
) -> Result<String, ProviderFieldsError> {
    let new_id = patch.new_id.trim().to_string();
    if !ModelGroupSection::is_valid_id(&new_id) {
        return Err(ProviderFieldsError::InvalidId);
    }
    if new_id != old_gid && cfg.model_group.iter().any(|g| g.id == new_id) {
        return Err(ProviderFieldsError::DuplicateId(new_id));
    }

    let (endpoint, responses_api) = patch.format.to_endpoint_and_responses();
    let slot = cfg
        .model_group
        .iter_mut()
        .find(|g| g.id == old_gid)
        .ok_or(ProviderFieldsError::GroupMissing)?;
    slot.id = new_id.clone();
    slot.label = patch.label;
    slot.endpoint = endpoint.to_string();
    slot.responses_api = responses_api;
    slot.base_url = patch.base_url;
    slot.api_key = patch.api_key;
    slot.auto_compact = patch.auto_compact;

    if new_id != old_gid {
        if cfg.active.group.as_deref() == Some(old_gid) {
            cfg.active.group = Some(new_id.clone());
        }
        if let Some(meta) = catalog.providers.remove(old_gid) {
            catalog.providers.insert(new_id.clone(), meta);
        }
    }
    Ok(new_id)
}

/// 删除指定供应商组，并返回删除后应接续选中的首个供应商 ID。
pub fn delete_provider(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    gid: &str,
) -> Option<String> {
    cfg.model_group.retain(|g| g.id != gid);
    catalog.providers.remove(gid);
    if cfg.active.group.as_deref() == Some(gid) {
        cfg.active.group = cfg.model_group.first().map(|g| g.id.clone());
    }
    cfg.model_group.first().map(|g| g.id.clone())
}

/// 切换供应商在聊天选择器中的可见开关。
pub fn toggle_provider_enabled(catalog: &mut ModelProvidersUiCatalog, gid: &str, enabled: bool) {
    catalog
        .providers
        .entry(gid.to_string())
        .or_default()
        .enabled = enabled;
}

/// 新增或更新指定供应商名下的单条模型配置。
pub fn upsert_model_entry(
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    original_id: Option<&str>,
    entry: ConfiguredModelEntry,
) {
    let meta = catalog.providers.entry(group_id.to_string()).or_default();
    let target_key = original_id.unwrap_or(&entry.id);
    if let Some(existing) = meta.models.iter_mut().find(|m| m.id == target_key) {
        *existing = entry;
    } else if let Some(dup) = meta.models.iter_mut().find(|m| m.id == entry.id) {
        *dup = entry;
    } else {
        meta.models.push(entry);
    }
}

/// 切换单个模型的启用开关，返回是否找到对应条目。
pub fn toggle_model_enabled(
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    model_id: &str,
    enabled: bool,
) -> bool {
    if let Some(meta) = catalog.providers.get_mut(group_id)
        && let Some(entry) = meta.models.iter_mut().find(|m| m.id == model_id)
    {
        entry.enabled = enabled;
        return true;
    }
    false
}

/// 删除单个模型配置条目，返回是否实际持有该供应商。
pub fn delete_model_entry(
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    model_id: &str,
) -> bool {
    if let Some(meta) = catalog.providers.get_mut(group_id) {
        meta.models.retain(|m| m.id != model_id);
        return true;
    }
    false
}

/// 将远端拉取的模型列表增量合并进侧车目录（保留已有自定义配置并回填默认窗口/视觉/档位）。
pub fn merge_fetched_models(
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    fetched: Vec<ProviderModelInfo>,
) -> MergeModelsStats {
    let total = fetched.len();
    let meta = catalog.providers.entry(group_id.to_string()).or_default();
    let mut existing: HashSet<String> = meta.models.iter().map(|m| m.id.clone()).collect();
    let mut added = 0usize;
    for info in fetched {
        if existing.insert(info.id.clone()) {
            let mut entry = ConfiguredModelEntry::from_model_id(&info.id, true);
            if info.context_window.is_some() {
                entry.context_window = info.context_window;
            }
            if info.max_output_tokens.is_some() {
                entry.max_output_tokens = info.max_output_tokens;
            }
            if let Some(v) = info.supports_vision {
                entry.input.image = v;
            }
            if let Some(levels) = info.effort_levels
                && !levels.is_empty()
            {
                entry.effort_levels = levels;
            }
            meta.models.push(entry);
            added += 1;
        }
    }
    MergeModelsStats { total, added }
}

/// 解析供应商有效连接信息（优先表单即时输入，回退凭据池与组默认 `base_url`）。
pub fn resolve_provider_endpoint(
    group: Option<&ModelGroupSection>,
    key_input: &str,
    base_input: &str,
    format: ApiFormat,
) -> (String, String, ApiFormat) {
    let key_trimmed = key_input.trim();
    let api_key = if key_trimmed.is_empty() {
        group
            .and_then(|g| {
                g.credentials
                    .iter()
                    .map(|c| c.api_key.trim())
                    .find(|k| !k.is_empty())
            })
            .unwrap_or("")
            .to_string()
    } else {
        key_trimmed.to_string()
    };
    let base_trimmed = base_input.trim();
    let base_url = if base_trimmed.is_empty() {
        group
            .and_then(|g| g.base_url.as_deref())
            .map(str::trim)
            .unwrap_or("")
            .to_string()
    } else {
        base_trimmed.to_string()
    };
    (base_url, api_key, format)
}

/// 解析 `[plugins.config.model-routing]`，缺省或非法时回落默认值。
pub fn parsed_model_routing_cfg(cfg: &ZhuyeConfig) -> ModelRoutingConfig {
    cfg.plugins
        .config
        .get("model-routing")
        .and_then(|v| serde_json::from_value::<ModelRoutingConfig>(v.clone()).ok())
        .unwrap_or_default()
}

/// 切换内置插件在 `[plugins].enabled_plugins` / `disabled_plugins` 中的启用状态。
pub fn set_bundled_plugin_flag(cfg: &mut ZhuyeConfig, name: &str, enable: bool) {
    let matches_name = |v: &String| v.split('@').next() == Some(name);
    if enable {
        cfg.plugins.disabled_plugins.retain(|v| !matches_name(v));
        if !bundled_plugin_default_on(name) && !cfg.plugins.enabled_plugins.iter().any(matches_name)
        {
            cfg.plugins.enabled_plugins.push(name.to_string());
        }
    } else {
        cfg.plugins.enabled_plugins.retain(|v| !matches_name(v));
        if !cfg.plugins.disabled_plugins.iter().any(matches_name) {
            cfg.plugins.disabled_plugins.push(name.to_string());
        }
    }
}

/// 翻转 `model-routing` 插件配置对象中的单个布尔字段。
pub fn toggle_model_routing_bool(cfg: &mut ZhuyeConfig, field: &str, next: bool) {
    let mut val = cfg
        .plugins
        .config
        .get("model-routing")
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    val.insert(field.to_string(), serde_json::Value::Bool(next));
    cfg.plugins
        .config
        .insert("model-routing".to_string(), serde_json::Value::Object(val));
}

/// 校验并把智能路由策略表单写入 `[plugins.config.model-routing]` 与 `[routing]`。
pub fn apply_routing_policy(
    cfg: &mut ZhuyeConfig,
    patch: RoutingPolicyPatch,
) -> Result<(), RoutingPolicyError> {
    let hysteresis: u32 = match patch.hysteresis_raw.trim().parse::<u32>() {
        Ok(v) if (1..=20).contains(&v) => v,
        _ => return Err(RoutingPolicyError::InvalidHysteresis),
    };
    let max_attempts_trimmed = patch.max_attempts_raw.trim();
    let max_attempts = if max_attempts_trimmed.is_empty() {
        None
    } else {
        match max_attempts_trimmed.parse::<u32>() {
            Ok(v) if v >= 1 => Some(v),
            _ => return Err(RoutingPolicyError::InvalidMaxAttempts),
        }
    };

    let mut mr = parsed_model_routing_cfg(cfg);
    mr.hysteresis = hysteresis;
    mr.tiers = TierBindingsConfig {
        cheap: patch.tier_cheap,
        standard: patch.tier_standard,
        flagship: patch.tier_flagship,
    };
    if let Ok(val) = serde_json::to_value(&mr) {
        cfg.plugins.config.insert("model-routing".to_string(), val);
    }

    let complexity = ComplexityRoutes {
        low: patch.eff_low,
        medium: patch.eff_medium,
        high: patch.eff_high,
        xhigh: patch.eff_xhigh,
        max: patch.eff_max,
        ultra: patch.eff_ultra,
    };
    let has_complexity = complexity.low.is_some()
        || complexity.medium.is_some()
        || complexity.high.is_some()
        || complexity.xhigh.is_some()
        || complexity.max.is_some()
        || complexity.ultra.is_some();

    let fallbacks: Vec<String> = patch
        .fallbacks_raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();

    let routing = cfg.routing.get_or_insert_with(RoutingSection::default);
    routing.max_attempts = max_attempts;
    routing.main.fallbacks = fallbacks;
    routing.main.complexity = has_complexity.then_some(complexity);
    Ok(())
}
