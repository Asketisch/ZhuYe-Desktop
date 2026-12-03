//! 供应商预设目录、API 线格式映射与单模型智能配置推导。

#[path = "presets_data.rs"]
mod presets_data;

use serde::{Deserialize, Serialize};
use zhuye_config::ModelGroupSection;
use zhuye_llm::reasoning_effort::{effort_menu_for_model, effort_wire_str};

use presets_data::PRESETS;

/// 供应商分类（对应设置左侧栏与「添加供应商」页面的两组分组）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetCategory {
    Zhipu,
    Other,
}

/// 界面可选 API 线格式（映射到 `[[model_group]].endpoint` 与 `responses_api`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApiFormat {
    AnthropicMessages,
    OpenAiChat,
    OpenAiResponses,
    GoogleGemini,
    Ollama,
}

impl ApiFormat {
    /// 下拉菜单展示顺序。
    pub const ALL: [Self; 5] = [
        Self::AnthropicMessages,
        Self::OpenAiChat,
        Self::OpenAiResponses,
        Self::GoogleGemini,
        Self::Ollama,
    ];

    /// 从配置中的 `endpoint` 与 `responses_api` 反推 UI 下拉值。
    pub fn from_group(endpoint: &str, responses_api: bool) -> Self {
        match endpoint.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Self::AnthropicMessages,
            "google" => Self::GoogleGemini,
            "ollama" => Self::Ollama,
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
        }
    }
}

/// 单个供应商预设卡片定义。
#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub category: PresetCategory,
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
}

/// 返回全部供应商预设列表（包含智谱与其他分类）。
pub fn provider_presets() -> &'static [ProviderPreset] {
    PRESETS
}

/// 按 preset ID 查找预设。
pub fn find_preset(id: &str) -> Option<&'static ProviderPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// 判定一个配置组是否归属于左侧「智谱」分组。
pub fn is_zhipu_group(group: &ModelGroupSection, preset_id: Option<&str>) -> bool {
    if let Some(pid) = preset_id
        && let Some(p) = find_preset(pid)
    {
        return p.category == PresetCategory::Zhipu;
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
    if let Some(pid) = preset_id
        && let Some(preset) = find_preset(pid)
    {
        return preset.icon_key;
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
