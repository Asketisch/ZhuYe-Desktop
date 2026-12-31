//! 预设家族上下文反推、图标推断、唯一组 ID 生成与模型默认能力推导。

use zhuye_config::ModelGroupSection;
use zhuye_llm::reasoning_effort::{effort_menu_for_model, effort_wire_str};

use super::{
    ApiFormat, PresetCategory, PresetRegion, ProviderPreset, ProviderPresetFamily, find_preset,
    find_preset_family, provider_presets,
};

/// 详情页中某个配置组所属的品牌家族与当前激活变体上下文。
#[derive(Debug, Clone)]
pub struct ResolvedPresetContext {
    pub family: &'static ProviderPresetFamily,
    pub active_variant: &'static ProviderPreset,
    pub regions: Vec<PresetRegion>,
    pub active_region: Option<PresetRegion>,
    pub plans: Vec<&'static ProviderPreset>,
}

pub(super) fn normalize_base_url(raw: &str) -> &str {
    raw.trim().trim_end_matches('/')
}

/// 判断给定展示名是否仍属于某品牌家族的默认名称（用于切换变体时决定是否自动改名）。
pub fn is_family_default_label(family_id: &str, label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return true;
    }
    if let Some(fam) = find_preset_family(family_id)
        && (fam.name_zh == trimmed || fam.name_en == trimmed)
    {
        return true;
    }
    provider_presets()
        .iter()
        .filter(|p| p.family_id == family_id)
        .any(|p| p.name_zh == trimmed || p.name_en == trimmed)
}

/// 解析某个配置组在预设目录中的所属品牌家族与当前激活变体。
pub fn resolve_preset_context(
    group: &ModelGroupSection,
    preset_id: Option<&str>,
) -> Option<ResolvedPresetContext> {
    let group_url = group
        .base_url
        .as_deref()
        .map(normalize_base_url)
        .unwrap_or("");
    let group_fmt = ApiFormat::from_group(&group.endpoint, group.responses_api);

    let initial = match preset_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some("custom") => return None,
        Some(pid) => find_preset(pid).filter(|p| !p.is_custom).or_else(|| {
            find_preset_family(pid)
                .filter(|f| !f.is_custom)
                .and_then(|f| find_preset(f.default_variant_zh))
        }),
        None => infer_variant_from_endpoint(&group.id, group_url, group_fmt),
    }?;

    let family = find_preset_family(initial.family_id).filter(|f| !f.is_custom)?;
    let initial_matches = normalize_base_url(initial.default_base_url) == group_url
        && initial.default_format == group_fmt;

    let active_variant = if initial_matches || group_url.is_empty() {
        initial
    } else {
        let variants = family.variants();
        variants
            .iter()
            .copied()
            .find(|v| {
                normalize_base_url(v.default_base_url) == group_url && v.default_format == group_fmt
            })
            .or_else(|| {
                variants
                    .iter()
                    .copied()
                    .find(|v| normalize_base_url(v.default_base_url) == group_url)
            })
            .unwrap_or(initial)
    };

    let regions = family.regions();
    let active_region = active_variant.region;
    let plans = family.plans_for(active_region);
    Some(ResolvedPresetContext {
        family,
        active_variant,
        regions,
        active_region,
        plans,
    })
}

fn infer_variant_from_endpoint(
    group_id: &str,
    group_url: &str,
    group_fmt: ApiFormat,
) -> Option<&'static ProviderPreset> {
    if group_url.is_empty() {
        return None;
    }
    let url_matches: Vec<_> = provider_presets()
        .iter()
        .filter(|p| !p.is_custom && normalize_base_url(p.default_base_url) == group_url)
        .collect();
    url_matches
        .iter()
        .copied()
        .find(|p| p.default_format == group_fmt && p.id == group_id)
        .or_else(|| {
            url_matches
                .iter()
                .copied()
                .find(|p| p.default_format == group_fmt)
        })
        .or_else(|| url_matches.into_iter().next())
}

/// 计算详情页「API 格式」下拉应列出的协议集合（按平台实际提供的端点过滤）。
///
/// - 无预设上下文（自定义供应商 / 未匹配品牌）→ 全量 `ApiFormat::ALL`。
/// - 有预设上下文但 Base URL 为用户自定义代理（非该品牌任一官方端点）→ 全量，不限制用户网关的协议。
/// - 其余 → 仅列出与当前激活变体同区域、同方案下各协议变体的 `default_format`（按 `ApiFormat::ALL` 顺序）；
///   若当前已选格式不在其中（存量配置），追加到末尾以保持选择有效，不静默改写用户配置。
pub fn supported_formats_for(
    ctx: Option<&ResolvedPresetContext>,
    base_url: &str,
    current: ApiFormat,
) -> Vec<ApiFormat> {
    let Some(ctx) = ctx else {
        return ApiFormat::ALL.to_vec();
    };
    let url = normalize_base_url(base_url);
    if !url.is_empty() && !ctx.family.has_official_base_url(url) {
        return ApiFormat::ALL.to_vec();
    }
    let siblings = ctx
        .family
        .variants_for(ctx.active_region, ctx.active_variant.plan_id);
    let mut out: Vec<ApiFormat> = ApiFormat::ALL
        .into_iter()
        .filter(|fmt| siblings.iter().any(|p| p.default_format == *fmt))
        .collect();
    if !out.contains(&current) {
        out.push(current);
    }
    out
}

/// 判定一个配置组是否归属于左侧「智谱」分组。
pub fn is_zhipu_group(group: &ModelGroupSection, preset_id: Option<&str>) -> bool {
    if let Some(pid) = preset_id {
        if let Some(p) = find_preset(pid) {
            return p.category == PresetCategory::Zhipu;
        }
        if let Some(f) = find_preset_family(pid) {
            return f.category == PresetCategory::Zhipu;
        }
    }
    let id = group.id.to_ascii_lowercase();
    let label = group.label.as_deref().unwrap_or("").to_ascii_lowercase();
    let url = group.base_url.as_deref().unwrap_or("").to_ascii_lowercase();
    id.contains("bigmodel")
        || id.contains("zhipu")
        || id.contains("zai")
        || label.contains("bigmodel")
        || label.contains("start plan")
        || label.contains("z.ai")
        || url.contains("bigmodel.cn")
        || url.contains("api.z.ai")
}

/// 根据 preset / 组 ID / 展示名 / Base URL 推断品牌图标 key。
pub fn infer_icon_key(
    id: &str,
    label: Option<&str>,
    base_url: Option<&str>,
    preset_id: Option<&str>,
) -> &'static str {
    if let Some(pid) = preset_id {
        if let Some(preset) = find_preset(pid) {
            return preset.icon_key;
        }
        if let Some(family) = find_preset_family(pid) {
            return family.icon_key;
        }
    }
    let joined = format!(
        "{} {} {}",
        id.to_ascii_lowercase(),
        label.unwrap_or("").to_ascii_lowercase(),
        base_url.unwrap_or("").to_ascii_lowercase()
    );
    const RULES: &[(&[&str], &str)] = &[
        (&["bigmodel", "zhipu"], "zhipu"),
        (&["z.ai", "zai", "start plan"], "zai"),
        (&["kimi", "moonshot"], "kimi"),
        (&["minimax"], "minimax"),
        (&["deepseek"], "deepseek"),
        (&["dashscope", "bailian", "aliyun", "qwen"], "bailian"),
        (&["xiaomimimo", "xiaomi", "mimo"], "xiaomi"),
        (&["tokenhub", "tencent"], "tencent"),
        (&["volces", "volcengine", "ark"], "volcengine"),
        (&["stepfun"], "stepfun"),
        (&["openai"], "openai"),
        (&["anthropic", "claude"], "anthropic"),
        (&["x.ai", "xai", "grok"], "xai"),
        (&["siliconflow"], "siliconflow"),
        (&["openrouter"], "openrouter"),
        (&["opencode"], "opencode"),
        (&["githubcopilot", "copilot"], "copilot"),
        (&["cursor.sh", "cursor.com", "cursor"], "cursor"),
        (&["generativelanguage", "google", "gemini"], "google"),
        (&["ollama", "11434"], "ollama"),
    ];
    for (needles, key) in RULES {
        if needles.iter().any(|n| joined.contains(n)) {
            return key;
        }
    }
    "custom"
}

/// 生成合法且在现有配置中唯一的模型组 ID。
pub fn next_unique_group_id(base: &str, existing: &[ModelGroupSection]) -> String {
    let cleaned: String = base
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let seed = cleaned.trim_matches('-');
    let seed = if seed.is_empty() || seed == "mock" {
        "custom-provider"
    } else {
        seed
    };
    if ModelGroupSection::is_valid_id(seed) && !existing.iter().any(|g| g.id == seed) {
        return seed.to_string();
    }
    for idx in 2..1000 {
        let candidate = format!("{seed}-{idx}");
        if ModelGroupSection::is_valid_id(&candidate) && !existing.iter().any(|g| g.id == candidate)
        {
            return candidate;
        }
    }
    format!("{seed}-new")
}

/// 顶部推荐供应商广告位条目（点击后自动填入 Base URL 与协议格式并聚焦 API Key 输入框）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPromoSlot {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub badge: String,
    pub icon_key: String,
    pub base_url: String,
    pub api_format: ApiFormat,
    pub default_models: Vec<String>,
}

/// 返回顶部非滚动推荐/合作供应商广告位（后续可直接在此配置或由远端下发）。
pub fn default_promo_slots() -> Vec<ProviderPromoSlot> {
    Vec::new()
}

/// 智能配置从 `models.dev` 目录推导出的默认模型元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SmartModelDefaults {
    pub context_window: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub supports_vision: bool,
    pub supports_reasoning: bool,
    pub effort_levels: Vec<String>,
}

/// 根据模型 ID 离线推导智能配置默认值（仅查询本地目录快照/静态表，不发网络请求）。
pub fn smart_model_defaults(model_id: &str) -> SmartModelDefaults {
    let id = model_id.trim();
    if id.is_empty() {
        return SmartModelDefaults::default();
    }
    let abilities = zhuye_llm::abilities_for(id);
    let efforts = if abilities.supports_reasoning.unwrap_or(false) {
        effort_menu_for_model(id)
            .into_iter()
            .map(|e| effort_wire_str(e).to_string())
            .collect()
    } else {
        Vec::new()
    };
    SmartModelDefaults {
        context_window: abilities.context_window,
        max_output_tokens: abilities.max_output_tokens,
        supports_vision: abilities.supports_vision.unwrap_or(false),
        supports_reasoning: abilities.supports_reasoning.unwrap_or(false),
        effort_levels: efforts,
    }
}
