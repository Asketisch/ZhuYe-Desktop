//! `desktop.toml` 桌面端 WASM 插件清单模型与严格校验。

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::contributions::{ActivationEvent, Contributions};
use crate::permissions::{PluginPermission, TrustMetadata};
use crate::{
    DEFAULT_IDLE_HIBERNATE_SECS, DEFAULT_WASM_CALL_TIMEOUT_MS, DEFAULT_WASM_MEMORY_LIMIT_MB,
    DESKTOP_PLUGIN_API_VERSION, MAX_WASM_MEMORY_LIMIT_MB,
};

/// 桌面插件清单期望的 WIT World 类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WasmWorldKind {
    /// 自动探测 `.wasm` 实际导出的接口（推荐，兼容全部轻量与全能插件）。
    #[default]
    Auto,
    /// `zhuye:desktop/desktop-plugin@0.1.0`
    DesktopPlugin,
    /// `zhuye:desktop/desktop-mini@0.1.0`
    DesktopMini,
    /// `zhuye:desktop/desktop-renderer@0.1.0`
    DesktopRenderer,
}

/// `[wasm]` 运行时规格声明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WasmRuntimeSpec {
    /// 相对于插件根目录的 `.wasm` 组件路径（如 `"./plugin.wasm"`）。
    pub entry: String,
    #[serde(default)]
    pub world: WasmWorldKind,
    /// 线性内存上限（MiB，默认 32，硬上限 128）。
    #[serde(default)]
    pub memory_limit_mb: Option<u32>,
    /// 单次导出调用超时（毫秒，默认 2000）。
    #[serde(default)]
    pub call_timeout_ms: Option<u64>,
    /// 闲置休眠秒数（默认 300；0 表示常驻直到插件停用）。
    #[serde(default)]
    pub idle_hibernate_secs: Option<u64>,
    /// 持久化 KV 字节配额上限（默认 65536）。
    #[serde(default)]
    pub max_kv_bytes: Option<usize>,
    /// 允许 `plugin-call` 互访的目标插件裸名白名单。
    #[serde(default)]
    pub allowed_peer_plugins: Vec<String>,
}

impl WasmRuntimeSpec {
    /// 解析钳制后的线性内存上限（MiB）。
    pub fn effective_memory_limit_mb(&self) -> u32 {
        self.memory_limit_mb
            .unwrap_or(DEFAULT_WASM_MEMORY_LIMIT_MB)
            .clamp(4, MAX_WASM_MEMORY_LIMIT_MB)
    }

    /// 解析钳制后的单次调用超时（毫秒）。
    pub fn effective_call_timeout_ms(&self) -> u64 {
        self.call_timeout_ms
            .unwrap_or(DEFAULT_WASM_CALL_TIMEOUT_MS)
            .clamp(50, 30_000)
    }

    /// 解析闲置休眠时长（秒）。
    pub fn effective_idle_hibernate_secs(&self) -> u64 {
        self.idle_hibernate_secs
            .unwrap_or(DEFAULT_IDLE_HIBERNATE_SECS)
    }
}

/// 位于 `<plugin_root>/desktop.toml` 的桌面端插件扩展清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopManifest {
    pub api_version: u32,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub min_desktop_version: Option<String>,
    #[serde(default)]
    pub trust: TrustMetadata,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub activation_events: Vec<ActivationEvent>,
    #[serde(default)]
    pub contributes: Contributions,
    #[serde(default)]
    pub wasm: Option<WasmRuntimeSpec>,
    /// 需要迁入 `zhuye-secrets` 加密存储的 `user_config` 敏感字段名。
    #[serde(default)]
    pub secret_config_fields: Vec<String>,
}

/// 清单解析或校验错误。
#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("解析 desktop.toml 失败: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("不支持的 desktop.toml api_version={actual}（当前宿主支持 {supported}）")]
    UnsupportedApiVersion { actual: u32, supported: u32 },
    #[error("min_desktop_version '{raw}' 不是合法 SemVer 范围: {reason}")]
    InvalidVersionReq { raw: String, reason: String },
    #[error("当前桌面版本 {current} 不满足插件要求 {required}")]
    DesktopTooOld { current: String, required: String },
    #[error("非法插件资源相对路径 '{path}'（禁止绝对路径、.. 或 NUL）")]
    UnsafeAssetPath { path: String },
    #[error("非法插件标识 '{id}'（仅允许小写字母、数字、-、_、.）")]
    InvalidId { id: String },
    #[error("WASM 入口路径必须以 .wasm 结尾: {path}")]
    InvalidWasmExtension { path: String },
    #[error("插件重复声明了相同的主题 ID: {id}")]
    DuplicateThemeId { id: String },
    #[error("插件重复声明了相同的视图 ID: {id}")]
    DuplicateViewId { id: String },
    #[error("插件重复声明了相同的命令 ID: {id}")]
    DuplicateCommandId { id: String },
}

/// 解析并严格校验 `desktop.toml` 文本内容（零宽容拒绝未知字段）。
pub fn parse_desktop_manifest(
    toml_str: &str,
    current_desktop_version: Option<&str>,
) -> Result<DesktopManifest, ManifestError> {
    let manifest: DesktopManifest = toml::from_str(toml_str)?;
    validate_desktop_manifest(&manifest, current_desktop_version)?;
    Ok(manifest)
}

/// 校验已反序列化的 [`DesktopManifest`] 语义约束。
pub fn validate_desktop_manifest(
    manifest: &DesktopManifest,
    current_desktop_version: Option<&str>,
) -> Result<(), ManifestError> {
    if manifest.api_version != DESKTOP_PLUGIN_API_VERSION {
        return Err(ManifestError::UnsupportedApiVersion {
            actual: manifest.api_version,
            supported: DESKTOP_PLUGIN_API_VERSION,
        });
    }
    if let Some(ref id) = manifest.id
        && !is_valid_plugin_slug(id)
    {
        return Err(ManifestError::InvalidId { id: id.clone() });
    }
    if let Some(ref req_raw) = manifest.min_desktop_version {
        let req =
            semver::VersionReq::parse(req_raw).map_err(|e| ManifestError::InvalidVersionReq {
                raw: req_raw.clone(),
                reason: e.to_string(),
            })?;
        if let Some(cur_raw) = current_desktop_version
            && let Ok(cur) = semver::Version::parse(cur_raw)
            && !req.matches(&cur)
        {
            return Err(ManifestError::DesktopTooOld {
                current: cur_raw.to_string(),
                required: req_raw.clone(),
            });
        }
    }
    if let Some(ref wasm) = manifest.wasm {
        ensure_safe_rel_path(&wasm.entry)?;
        if !wasm.entry.ends_with(".wasm") {
            return Err(ManifestError::InvalidWasmExtension {
                path: wasm.entry.clone(),
            });
        }
    }

    let mut theme_ids = std::collections::BTreeSet::new();
    for theme in &manifest.contributes.themes {
        ensure_safe_rel_path(&theme.path)?;
        if !theme_ids.insert(theme.id.as_str()) {
            return Err(ManifestError::DuplicateThemeId {
                id: theme.id.clone(),
            });
        }
    }
    for locale in &manifest.contributes.locales {
        ensure_safe_rel_path(&locale.path)?;
    }
    if let Some(ref icons) = manifest.contributes.icons {
        ensure_safe_rel_path(&icons.dir)?;
    }
    for sound in &manifest.contributes.sounds {
        ensure_safe_rel_path(&sound.path)?;
    }

    let mut view_ids = std::collections::BTreeSet::new();
    for view in &manifest.contributes.views {
        if !view_ids.insert(view.id.as_str()) {
            return Err(ManifestError::DuplicateViewId {
                id: view.id.clone(),
            });
        }
    }
    let mut cmd_ids = std::collections::BTreeSet::new();
    for cmd in &manifest.contributes.commands {
        if !cmd_ids.insert(cmd.id.as_str()) {
            return Err(ManifestError::DuplicateCommandId { id: cmd.id.clone() });
        }
    }
    Ok(())
}

/// 校验插件标识是否为安全小写 slug。
pub fn is_valid_plugin_slug(raw: &str) -> bool {
    !raw.is_empty()
        && raw.len() <= 64
        && raw
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && raw.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        })
}

/// 检查插件清单声明的资源相对路径是否安全（不含 `..`、绝对路径、反斜杠、盘符前缀或 NUL）。
pub fn is_safe_rel_asset_path(raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
        return false;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn ensure_safe_rel_path(raw: &str) -> Result<(), ManifestError> {
    if is_safe_rel_asset_path(raw) {
        Ok(())
    } else {
        Err(ManifestError::UnsafeAssetPath {
            path: raw.to_string(),
        })
    }
}
