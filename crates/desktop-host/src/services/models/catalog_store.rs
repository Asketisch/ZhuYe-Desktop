//! 模型供应商与模型列表的桌面 UI 元数据持久化（侧车文件 `model-providers-ui.json`），
//! 并与 `~/.zhuye/config.toml`（`[[model_group]]`、`[context_windows]`）保持双向同步。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_config::ZhuyeConfig;

use super::presets::{infer_icon_key, smart_model_defaults};
use crate::error::{HostError, HostResult};

const SCHEMA_VERSION: u32 = 1;

fn default_true() -> bool {
    true
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// 模型输入模态支持标志。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInputFlags {
    /// 文本输入始终启用且在界面上锁定。
    #[serde(default = "default_true")]
    pub text: bool,
    #[serde(default)]
    pub image: bool,
    #[serde(default)]
    pub video: bool,
    #[serde(default)]
    pub pdf: bool,
}

impl Default for ModelInputFlags {
    fn default() -> Self {
        Self {
            text: true,
            image: false,
            video: false,
            pdf: false,
        }
    }
}

/// 模型扩展能力开关（对齐「高级配置 -> 模型能力」）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilityFlags {
    #[serde(default)]
    pub structured_output: bool,
    #[serde(default)]
    pub web_search: bool,
    #[serde(default)]
    pub system_in_conversation: bool,
}

/// 单个模型在 UI 中的完整配置条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfiguredModelEntry {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub smart_config: bool,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub input: ModelInputFlags,
    #[serde(default)]
    pub capabilities: ModelCapabilityFlags,
    #[serde(default)]
    pub effort_levels: Vec<String>,
    #[serde(default)]
    pub effort_param_mapping: String,
}

impl ConfiguredModelEntry {
    /// 用模型 ID 与 `smart_config` 初始化一条模型配置（开启智能配置时自动回填目录能力）。
    pub fn from_model_id(id: impl Into<String>, smart_config: bool) -> Self {
        let model_id = id.into().trim().to_string();
        let mut entry = Self {
            id: model_id.clone(),
            enabled: true,
            smart_config,
            context_window: None,
            max_output_tokens: None,
            input: ModelInputFlags::default(),
            capabilities: ModelCapabilityFlags::default(),
            effort_levels: Vec::new(),
            effort_param_mapping: String::new(),
        };
        if smart_config && !model_id.is_empty() {
            entry.apply_smart_defaults();
        }
        entry
    }

    /// 用 `models.dev` 目录快照补全当前模型的能力字段。
    pub fn apply_smart_defaults(&mut self) {
        let smart = smart_model_defaults(&self.id);
        if smart.context_window.is_some() {
            self.context_window = smart.context_window;
        }
        if smart.max_output_tokens.is_some() {
            self.max_output_tokens = smart.max_output_tokens;
        }
        self.input.text = true;
        self.input.image = smart.supports_vision;
        if !smart.effort_levels.is_empty() {
            self.effort_levels = smart.effort_levels;
        }
    }
}

/// 单个供应商（模型组）的 UI 元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderUiMeta {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub preset_id: Option<String>,
    #[serde(default)]
    pub icon_key: Option<String>,
    #[serde(default)]
    pub models: Vec<ConfiguredModelEntry>,
}

impl Default for ProviderUiMeta {
    fn default() -> Self {
        Self {
            enabled: true,
            preset_id: None,
            icon_key: None,
            models: Vec::new(),
        }
    }
}

/// 全部供应商的 UI 侧车配置集合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProvidersUiCatalog {
    #[serde(default = "default_schema_version")]
    pub version: u32,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderUiMeta>,
}

impl Default for ModelProvidersUiCatalog {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            providers: BTreeMap::new(),
        }
    }
}

impl ModelProvidersUiCatalog {
    /// 默认侧车文件路径（`<data_dir>/model-providers-ui.json`）。
    pub fn default_path() -> PathBuf {
        zhuye_config::data_path_or_relative(&["model-providers-ui.json"])
    }

    /// 从默认路径读取目录；不存在或损坏时返回空目录。
    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// 从指定路径读取目录；不存在或解析失败时回落默认。
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// 原子保存到默认路径。
    pub fn save_default(&self) -> HostResult<()> {
        self.save_to(&Self::default_path())
    }

    /// 原子保存到指定路径。
    pub fn save_to(&self, path: &Path) -> HostResult<()> {
        let payload = serde_json::to_string_pretty(self).map_err(|e| HostError {
            msg: format!("serialize model providers catalog: {e}"),
        })?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::persistence::write_atomic(path, payload.as_bytes())?;
        Ok(())
    }

    /// 查询某供应商是否启用（未登记的既有组默认视为启用）。
    pub fn is_provider_enabled(&self, group_id: &str) -> bool {
        self.providers
            .get(group_id.trim())
            .is_none_or(|meta| meta.enabled)
    }

    /// 取展示用图标 key，缺省按组 ID / 名称 / URL 自动推断。
    pub fn icon_key_for(&self, group: &zhuye_config::ModelGroupSection) -> String {
        if let Some(meta) = self.providers.get(group.id.trim())
            && let Some(key) = meta.icon_key.as_deref()
            && !key.trim().is_empty()
        {
            return key.to_string();
        }
        let preset_id = self
            .providers
            .get(group.id.trim())
            .and_then(|m| m.preset_id.as_deref());
        infer_icon_key(
            &group.id,
            group.label.as_deref(),
            group.base_url.as_deref(),
            preset_id,
        )
        .to_string()
    }

    /// 将当前 `ZhuyeConfig` 与 UI 侧车结构对齐，返回是否发生变更。
    pub fn reconcile_with_config(&mut self, cfg: &ZhuyeConfig) -> bool {
        let mut changed = false;
        let active_ids: HashSet<&str> = cfg
            .model_group
            .iter()
            .map(|g| g.id.trim())
            .filter(|id| !id.is_empty())
            .collect();

        let prev_len = self.providers.len();
        self.providers
            .retain(|id, _| active_ids.contains(id.as_str()));
        if self.providers.len() != prev_len {
            changed = true;
        }

        for group in &cfg.model_group {
            let gid = group.id.trim();
            if gid.is_empty() {
                continue;
            }
            let is_new = !self.providers.contains_key(gid);
            let meta = self.providers.entry(gid.to_string()).or_default();
            if meta.icon_key.is_none() {
                meta.icon_key = Some(
                    infer_icon_key(
                        gid,
                        group.label.as_deref(),
                        group.base_url.as_deref(),
                        meta.preset_id.as_deref(),
                    )
                    .to_string(),
                );
                changed = true;
            }
            if is_new || meta.models.is_empty() {
                let mut seeded = collect_seed_models_from_group(group, cfg);
                if !seeded.is_empty() {
                    meta.models.append(&mut seeded);
                    changed = true;
                }
            } else {
                // 同步外部 TOML `[context_windows]` 覆盖到未手动填写窗口的模型
                for entry in &mut meta.models {
                    if entry.context_window.is_none()
                        && let Some(cw) = cfg
                            .context_windows
                            .as_ref()
                            .and_then(|s| s.lookup(&entry.id))
                    {
                        entry.context_window = Some(cw);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// 将 UI 中的模型清单与上下文窗口覆盖回写到 `ZhuyeConfig`。
    pub fn sync_to_zhuye_config(&self, cfg: &mut ZhuyeConfig) {
        for group in &mut cfg.model_group {
            let gid = group.id.trim();
            let Some(meta) = self.providers.get(gid) else {
                continue;
            };
            let current = group.model.as_deref().map(str::trim).unwrap_or("");
            let current_is_enabled = !current.is_empty()
                && meta
                    .models
                    .iter()
                    .any(|m| m.enabled && m.id.trim() == current);
            if !current_is_enabled {
                group.model = meta
                    .models
                    .iter()
                    .find(|m| m.enabled && !m.id.trim().is_empty())
                    .map(|m| m.id.trim().to_string());
            }
        }

        // 同步各配置模型的 `[context_windows]` 覆盖（键按 engine 口径归一化）
        let entries = &mut cfg
            .context_windows
            .get_or_insert_with(Default::default)
            .entries;
        for meta in self.providers.values() {
            for model in &meta.models {
                let norm = normalize_context_window_key(&model.id);
                if norm.is_empty() {
                    continue;
                }
                if let Some(cw) = model.context_window
                    && cw > 0
                {
                    entries.insert(norm, cw);
                } else {
                    entries.remove(&norm);
                }
            }
        }
        if entries.is_empty() {
            cfg.context_windows = None;
        }
    }
}

fn collect_seed_models_from_group(
    group: &zhuye_config::ModelGroupSection,
    cfg: &ZhuyeConfig,
) -> Vec<ConfiguredModelEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let candidates = group.model.iter().chain(
        group
            .credentials
            .iter()
            .filter_map(|cred| cred.model.as_ref()),
    );
    for raw in candidates {
        let id = raw.trim();
        if id.is_empty() || id.eq_ignore_ascii_case("free") || !seen.insert(id.to_string()) {
            continue;
        }
        let mut entry = ConfiguredModelEntry::from_model_id(id, true);
        if entry.context_window.is_none()
            && let Some(cw) = cfg.context_windows.as_ref().and_then(|s| s.lookup(id))
        {
            entry.context_window = Some(cw);
        }
        out.push(entry);
    }
    out
}

/// 归一化模型 ID 为 `[context_windows]` 的查找键（与 `zhuye_config::ContextWindowsSection` 同口径）。
pub fn normalize_context_window_key(model_id: &str) -> String {
    let no_provider = model_id.rsplit_once('/').map_or(model_id, |(_, m)| m);
    let no_tag = no_provider.split(':').next().unwrap_or(no_provider);
    no_tag.trim().to_ascii_lowercase()
}

/// 对话区模型选择器展示条目（由宿主机配置 + UI 侧车共同汇聚）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatModelTarget {
    pub group_id: String,
    pub group_label: String,
    pub model: String,
    pub credential_label: Option<String>,
    pub context_window: Option<u32>,
    pub supports_vision: bool,
}

/// 收集所有**已启用供应商**名下**已启用模型**，供聊天底部模型选择器使用。
pub fn collect_chat_model_targets(
    cfg: &ZhuyeConfig,
    catalog: &ModelProvidersUiCatalog,
) -> Vec<ChatModelTarget> {
    let mut targets = Vec::new();
    for group in &cfg.model_group {
        let gid = group.id.trim();
        if gid.is_empty() || !catalog.is_provider_enabled(gid) {
            continue;
        }
        let glabel = group.display_label().to_string();
        let mut emitted_models = HashSet::new();
        let mut known_in_meta = HashSet::new();
        if let Some(meta) = catalog.providers.get(gid) {
            for model in &meta.models {
                let mid = model.id.trim();
                if mid.is_empty() {
                    continue;
                }
                known_in_meta.insert(mid.to_string());
                if !model.enabled || !emitted_models.insert(mid.to_string()) {
                    continue;
                }
                targets.push(ChatModelTarget {
                    group_id: gid.to_string(),
                    group_label: glabel.clone(),
                    model: mid.to_string(),
                    credential_label: None,
                    context_window: model.context_window,
                    supports_vision: model.input.image,
                });
            }
        }
        let multi_cred = group.credentials.len() > 1;
        for cred in &group.credentials {
            if let Some(cm) = cred
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && (multi_cred
                    || (!known_in_meta.contains(cm) && emitted_models.insert(cm.to_string())))
            {
                targets.push(ChatModelTarget {
                    group_id: gid.to_string(),
                    group_label: glabel.clone(),
                    model: cm.to_string(),
                    credential_label: Some(cred.label.clone()),
                    context_window: cfg.context_windows.as_ref().and_then(|s| s.lookup(cm)),
                    supports_vision: false,
                });
            }
        }
        if targets.iter().all(|t| t.group_id != gid) {
            let fallback_model = group
                .model
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            targets.push(ChatModelTarget {
                group_id: gid.to_string(),
                group_label: glabel,
                model: fallback_model.clone(),
                credential_label: None,
                context_window: (!fallback_model.is_empty())
                    .then(|| {
                        cfg.context_windows
                            .as_ref()
                            .and_then(|s| s.lookup(&fallback_model))
                    })
                    .flatten(),
                supports_vision: false,
            });
        }
    }
    targets
}

/// 将上下文窗口 token 数格式化为紧凑胶囊文本（如 `1M`、`200K`、`128K`）。
pub fn format_window_badge(tokens: Option<u32>) -> Option<String> {
    let t = tokens?;
    if t == 0 {
        return None;
    }
    if t >= 1_000_000 {
        if t % 1_000_000 == 0 {
            Some(format!("{}M", t / 1_000_000))
        } else {
            Some(format!("{:.1}M", f64::from(t) / 1_000_000.0))
        }
    } else if t >= 1_000 {
        Some(format!("{}K", t / 1_000))
    } else {
        Some(format!("{t}"))
    }
}
