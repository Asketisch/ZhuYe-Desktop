//! 供应商预设目录、聚合品牌家族与 API 线格式映射。

#[path = "presets_data.rs"]
mod presets_data;
#[path = "presets_data_formats.rs"]
mod presets_data_formats;
#[path = "presets_data_global.rs"]
mod presets_data_global;
#[path = "presets_families_data.rs"]
mod presets_families_data;
#[path = "presets_resolve.rs"]
mod presets_resolve;

use serde::{Deserialize, Serialize};

use presets_data::all_presets;
use presets_families_data::PRESET_FAMILIES;
use presets_resolve::normalize_base_url;

pub use presets_resolve::{
    ProviderPromoSlot, ResolvedPresetContext, SmartModelDefaults, default_promo_slots,
    infer_icon_key, is_family_default_label, is_zhipu_group, next_unique_group_id,
    resolve_preset_context, smart_model_defaults, supported_formats_for,
};

/// 供应商分类（对应设置左侧栏「智谱 / 自定义供应商」分组）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetCategory {
    Zhipu,
    Other,
}

/// 供应商站点/节点区域（每个品牌最多区分国内与海外两个选项卡）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresetRegion {
    Domestic,
    Overseas,
}

/// 界面可选 API 线格式（映射到 `[[model_group]].endpoint` 与 `responses_api`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiFormat {
    AnthropicMessages,
    OpenAiChat,
    OpenAiResponses,
    GoogleGemini,
    Ollama,
    CursorConnect,
}

impl ApiFormat {
    /// 下拉菜单展示顺序。
    pub const ALL: [Self; 6] = [
        Self::AnthropicMessages,
        Self::OpenAiChat,
        Self::OpenAiResponses,
        Self::GoogleGemini,
        Self::Ollama,
        Self::CursorConnect,
    ];

    /// 从配置中的 `endpoint` 与 `responses_api` 反推 UI 下拉值。
    pub fn from_group(endpoint: &str, responses_api: bool) -> Self {
        match endpoint.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Self::AnthropicMessages,
            "google" => Self::GoogleGemini,
            "ollama" => Self::Ollama,
            "cursor" => Self::CursorConnect,
            "openai" if responses_api => Self::OpenAiResponses,
            _ => Self::OpenAiChat,
        }
    }

    /// 转换回配置 schema 使用的 `(endpoint, responses_api)`。
    pub fn to_endpoint_and_responses(self) -> (&'static str, bool) {
        match self {
            Self::AnthropicMessages => ("anthropic", false),
            Self::OpenAiChat => ("openai", false),
            Self::OpenAiResponses => ("openai", true),
            Self::GoogleGemini => ("google", false),
            Self::Ollama => ("ollama", false),
            Self::CursorConnect => ("cursor", false),
        }
    }

    /// UI 下拉展示文案（与设计稿一致，含协议路径后缀）。
    pub fn label(self) -> &'static str {
        match self {
            Self::AnthropicMessages => "Anthropic Messages (/v1/messages)",
            Self::OpenAiChat => "OpenAI Chat Completions (/v1/chat/completions)",
            Self::OpenAiResponses => "OpenAI Responses (/v1/responses)",
            Self::GoogleGemini => "Google Gemini",
            Self::Ollama => "Ollama (/api/chat)",
            Self::CursorConnect => "Cursor Connect (/agent.v1.AgentService)",
        }
    }
}

/// 聚合后的品牌预设卡片定义（用于「添加供应商」按品牌单卡展示）。
#[derive(Debug, Clone, Copy)]
pub struct ProviderPresetFamily {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub category: PresetCategory,
    pub icon_key: &'static str,
    /// `true` 表示该品牌的区域选项卡展示接入节点（如广州 / 新加坡），否则展示国内 / 海外站点。
    pub region_kind_is_node: bool,
    pub domestic_label_zh: Option<&'static str>,
    pub domestic_label_en: Option<&'static str>,
    pub overseas_label_zh: Option<&'static str>,
    pub overseas_label_en: Option<&'static str>,
    pub default_variant_zh: &'static str,
    pub default_variant_en: &'static str,
    pub is_custom: bool,
}

impl ProviderPresetFamily {
    /// 按当前界面是否中文返回品牌展示名。
    pub fn display_name(&self, is_zh: bool) -> &'static str {
        if is_zh { self.name_zh } else { self.name_en }
    }

    /// 按语言返回点击该品牌卡时默认创建的变体 ID。
    pub fn default_variant_id(&self, is_zh: bool) -> &'static str {
        if is_zh {
            self.default_variant_zh
        } else {
            self.default_variant_en
        }
    }

    /// 返回指定区域选项卡的本地化标签。
    pub fn region_label(&self, region: PresetRegion, is_zh: bool) -> &'static str {
        match (region, is_zh) {
            (PresetRegion::Domestic, true) => self.domestic_label_zh.unwrap_or("国内"),
            (PresetRegion::Domestic, false) => self.domestic_label_en.unwrap_or("China"),
            (PresetRegion::Overseas, true) => self.overseas_label_zh.unwrap_or("海外"),
            (PresetRegion::Overseas, false) => self.overseas_label_en.unwrap_or("Global"),
        }
    }

    /// 枚举属于该品牌的全部预设变体。
    pub fn variants(&self) -> Vec<&'static ProviderPreset> {
        provider_presets()
            .iter()
            .filter(|p| p.family_id == self.id)
            .collect()
    }

    /// 枚举该品牌涵盖的区域列表（保持 Domestic 在前，最多 2 项）。
    pub fn regions(&self) -> Vec<PresetRegion> {
        let mut out = Vec::new();
        for reg in [PresetRegion::Domestic, PresetRegion::Overseas] {
            if provider_presets()
                .iter()
                .any(|p| p.family_id == self.id && p.region == Some(reg))
            {
                out.push(reg);
            }
        }
        out
    }

    /// 枚举指定区域下按 `plan_id` 去重后的可选方案代表变体。
    pub fn plans_for(&self, region: Option<PresetRegion>) -> Vec<&'static ProviderPreset> {
        let mut out: Vec<&'static ProviderPreset> = Vec::new();
        for p in provider_presets()
            .iter()
            .filter(|p| p.family_id == self.id && p.region == region)
        {
            if !out.iter().any(|existing| existing.plan_id == p.plan_id) {
                out.push(p);
            }
        }
        out
    }

    /// 枚举与指定区域、方案一致的全部协议变体（即该平台在该方案下实际提供端点的协议集合）。
    pub fn variants_for(
        &self,
        region: Option<PresetRegion>,
        plan_id: &str,
    ) -> Vec<&'static ProviderPreset> {
        provider_presets()
            .iter()
            .filter(|p| p.family_id == self.id && p.region == region && p.plan_id == plan_id)
            .collect()
    }

    /// 切换区域时优先匹配同 `plan_id` 且同协议格式的变体，其次同 `plan_id` 任一协议，最后回落该区域首个变体。
    pub fn pick_variant_for_region(
        &self,
        region: PresetRegion,
        preferred_plan_id: Option<&str>,
        preferred_format: ApiFormat,
    ) -> Option<&'static ProviderPreset> {
        let in_region: Vec<_> = provider_presets()
            .iter()
            .filter(|p| p.family_id == self.id && p.region == Some(region))
            .collect();
        if let Some(plan) = preferred_plan_id {
            let same_plan: Vec<_> = in_region
                .iter()
                .copied()
                .filter(|p| p.plan_id == plan)
                .collect();
            if let Some(matched) = same_plan
                .iter()
                .copied()
                .find(|p| p.default_format == preferred_format)
            {
                return Some(matched);
            }
            if let Some(matched) = same_plan.into_iter().next() {
                return Some(matched);
            }
        }
        in_region.into_iter().next()
    }

    /// 切换方案时优先保持当前 `ApiFormat` 协议一致的变体，否则回落该方案首个变体。
    pub fn pick_variant_for_plan(
        &self,
        region: Option<PresetRegion>,
        plan_id: &str,
        preferred_format: ApiFormat,
    ) -> Option<&'static ProviderPreset> {
        let in_plan: Vec<_> = provider_presets()
            .iter()
            .filter(|p| p.family_id == self.id && p.region == region && p.plan_id == plan_id)
            .collect();
        in_plan
            .iter()
            .copied()
            .find(|p| p.default_format == preferred_format)
            .or_else(|| in_plan.into_iter().next())
    }

    /// 判断给定 `base_url` 是否为该品牌任一官方预设地址（忽略空白与末尾斜杠）。
    pub fn has_official_base_url(&self, base_url: &str) -> bool {
        let norm = normalize_base_url(base_url);
        !norm.is_empty()
            && provider_presets()
                .iter()
                .filter(|p| p.family_id == self.id && !p.is_custom)
                .any(|p| normalize_base_url(p.default_base_url) == norm)
    }
}

/// 单个供应商具体变体预设定义。
#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub family_id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub category: PresetCategory,
    pub region: Option<PresetRegion>,
    pub plan_id: &'static str,
    pub plan_label_zh: &'static str,
    pub plan_label_en: &'static str,
    pub icon_key: &'static str,
    pub default_base_url: &'static str,
    pub default_format: ApiFormat,
    pub default_models: &'static [&'static str],
    pub is_custom: bool,
}

impl ProviderPreset {
    /// 按当前界面是否中文返回本地化名称。
    pub fn display_name(&self, is_zh: bool) -> &'static str {
        if is_zh { self.name_zh } else { self.name_en }
    }

    /// 按当前界面是否中文返回方案选项卡文案。
    pub fn plan_label(&self, is_zh: bool) -> &'static str {
        if is_zh {
            self.plan_label_zh
        } else {
            self.plan_label_en
        }
    }
}

/// 返回全部具体供应商预设变体列表（含全部历史变体 ID，保证向后兼容）。
pub fn provider_presets() -> &'static [ProviderPreset] {
    all_presets()
}

/// 返回聚合后的 16 个品牌家族列表（供「添加供应商」两栏网格渲染）。
pub fn provider_preset_families() -> &'static [ProviderPresetFamily] {
    PRESET_FAMILIES
}

/// 按具体变体 preset ID 查找预设。
pub fn find_preset(id: &str) -> Option<&'static ProviderPreset> {
    provider_presets().iter().find(|p| p.id == id)
}

/// 按品牌家族 ID 查找聚合预设家族。
pub fn find_preset_family(id: &str) -> Option<&'static ProviderPresetFamily> {
    PRESET_FAMILIES.iter().find(|f| f.id == id)
}
