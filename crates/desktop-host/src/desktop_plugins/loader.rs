//! 桌面插件清单扫描、路径越界防逃逸、资源预加载与 Ed25519 签名探测。

use std::path::{Path, PathBuf};

use zhuye_plugin::{PluginId, PluginManager};
use zhuye_plugin_api::{
    DESKTOP_PLUGIN_MANIFEST_FILE, DesktopManifest, LoadedLocalePack, LoadedThemePack,
    MAX_WASM_FILE_BYTES, TrustTier, is_safe_rel_asset_path, parse_desktop_manifest,
};
use zhuye_wasm::{WasmTrustPolicy, sidecar_path_for, verify_wasm_file_signature};

use super::themes_locales::{load_locale_pack, load_theme_pack};

/// 单个已成功扫描的桌面插件（可能为 Tier 0 纯声明包或 Tier 1 WASM 组件）。
#[derive(Debug, Clone)]
pub(crate) struct LoadedDesktopPlugin {
    pub(crate) plugin_id: String,
    pub(crate) version: String,
    pub(crate) trust_tier: TrustTier,
    pub(crate) manifest: DesktopManifest,
    pub(crate) wasm_path: Option<PathBuf>,
    pub(crate) wasm_bytes: u64,
    pub(crate) signature_verified: bool,
    pub(crate) themes: Vec<LoadedThemePack>,
    pub(crate) locales: Vec<LoadedLocalePack>,
}

/// 全量扫描结果。
#[derive(Debug, Default)]
pub(crate) struct ScanOutcome {
    pub(crate) plugins: Vec<LoadedDesktopPlugin>,
    pub(crate) themes: Vec<LoadedThemePack>,
    pub(crate) locales: Vec<LoadedLocalePack>,
    pub(crate) errors: Vec<(String, String)>,
}

/// 在已规范化的插件根目录下解析相对资产路径，严禁 `..`、绝对路径或符号链接逃逸。
pub(crate) fn resolve_safe_plugin_file(canon_root: &Path, rel: &str) -> Result<PathBuf, String> {
    if !is_safe_rel_asset_path(rel) {
        return Err(format!("非法插件相对路径: '{rel}'"));
    }
    let joined = canon_root.join(rel);
    let canon_target = joined
        .canonicalize()
        .map_err(|e| format!("无法访问插件资源 '{rel}': {e}"))?;
    if !canon_target.starts_with(canon_root) {
        return Err(format!("插件资源路径越界（拒绝符号链接逃逸）: '{rel}'"));
    }
    Ok(canon_target)
}

/// 读取单个插件根目录的 `desktop.toml` 及关联主题/语言包与 `.wasm` 入口元数据。
pub(crate) fn load_single_desktop_plugin(
    fallback_id: &str,
    version: &str,
    root_dir: &Path,
    trust_tier: TrustTier,
    trusted_keys_hex: &[String],
) -> Result<Option<LoadedDesktopPlugin>, String> {
    if !zhuye_plugin_api::is_valid_plugin_slug(fallback_id) {
        return Err(format!("非法插件安装标识: '{fallback_id}'"));
    }
    let manifest_path = root_dir.join(DESKTOP_PLUGIN_MANIFEST_FILE);
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let canon_root = root_dir
        .canonicalize()
        .map_err(|e| format!("规范化插件目录 {} 失败: {e}", root_dir.display()))?;
    let canon_manifest = manifest_path
        .canonicalize()
        .map_err(|e| format!("规范化 desktop.toml 失败: {e}"))?;
    if !canon_manifest.starts_with(&canon_root) {
        return Err("desktop.toml 指向插件目录外部（已拒绝）".to_string());
    }
    let raw = std::fs::read_to_string(&canon_manifest)
        .map_err(|e| format!("读取 desktop.toml 失败: {e}"))?;
    let manifest =
        parse_desktop_manifest(&raw, Some(env!("CARGO_PKG_VERSION"))).map_err(|e| e.to_string())?;
    // 修复原因/依据：防止社区或开发插件通过伪造 desktop.toml 的 id 字段冒充其他插件以复用其授权与密钥命名空间。
    if let Some(ref declared_id) = manifest.id
        && declared_id != fallback_id
    {
        return Err(format!(
            "desktop.toml 声明的插件 ID '{declared_id}' 与安装标识 '{fallback_id}' 不一致（已拒绝）"
        ));
    }
    let plugin_id = fallback_id.to_string();

    let (wasm_path, wasm_bytes, signature_verified) = if let Some(ref wasm_spec) = manifest.wasm {
        let wp = resolve_safe_plugin_file(&canon_root, &wasm_spec.entry)?;
        let meta = std::fs::metadata(&wp).map_err(|e| format!("读取 WASM 文件信息失败: {e}"))?;
        if !meta.is_file() {
            return Err(format!("WASM 入口不是普通文件: {}", wasm_spec.entry));
        }
        if meta.len() > MAX_WASM_FILE_BYTES {
            return Err(format!(
                "WASM 文件超过体积上限（{} > {MAX_WASM_FILE_BYTES} 字节）",
                meta.len()
            ));
        }
        let sig_exists = sidecar_path_for(&wp).is_file();
        let verified = if sig_exists && !trusted_keys_hex.is_empty() {
            verify_wasm_file_signature(
                &wp,
                &WasmTrustPolicy::RequireSignature {
                    trusted_public_keys_hex: trusted_keys_hex.to_vec(),
                },
            )
            .map_err(|e| e.to_string())?;
            true
        } else {
            false
        };
        (Some(wp), meta.len(), verified)
    } else {
        (None, 0, false)
    };

    let mut themes = Vec::with_capacity(manifest.contributes.themes.len());
    for spec in &manifest.contributes.themes {
        themes.push(load_theme_pack(&plugin_id, &canon_root, spec)?);
    }
    let mut locales = Vec::with_capacity(manifest.contributes.locales.len());
    for spec in &manifest.contributes.locales {
        locales.push(load_locale_pack(&plugin_id, &canon_root, spec)?);
    }

    Ok(Some(LoadedDesktopPlugin {
        plugin_id,
        version: version.to_string(),
        trust_tier,
        manifest,
        wasm_path,
        wasm_bytes,
        signature_verified,
        themes,
        locales,
    }))
}

/// 扫描全部已启用已安装插件（叠加可选 `dev-links.json` 开发链接）。
pub(crate) fn scan_desktop_plugins(
    plugins_root: Option<&Path>,
    enabled_raw: &[String],
    disabled_raw: &[String],
    dev_links: &[(String, PathBuf)],
    trusted_keys_hex: &[String],
) -> ScanOutcome {
    let mut out = ScanOutcome::default();
    let bare = |s: &str| {
        PluginId::parse_user_input(s)
            .map(|id| id.name().to_string())
            .unwrap_or_else(|_| s.split('@').next().unwrap_or(s).trim().to_string())
    };
    let enabled: std::collections::HashSet<String> = enabled_raw.iter().map(|s| bare(s)).collect();
    let disabled: std::collections::HashSet<String> =
        disabled_raw.iter().map(|s| bare(s)).collect();

    let mut seen = std::collections::HashSet::new();

    // 1. 开发模式链接优先（始终标注 TrustTier::LocalDev）。
    for (id, dir) in dev_links {
        if !dir.is_dir() {
            out.errors
                .push((id.clone(), format!("开发链接目录不存在: {}", dir.display())));
            continue;
        }
        match load_single_desktop_plugin(
            id,
            "0.0.0-dev",
            dir,
            TrustTier::LocalDev,
            trusted_keys_hex,
        ) {
            Ok(Some(loaded)) => {
                seen.insert(loaded.plugin_id.clone());
                out.themes.extend(loaded.themes.clone());
                out.locales.extend(loaded.locales.clone());
                out.plugins.push(loaded);
            }
            Ok(None) => {}
            Err(e) => out.errors.push((id.clone(), e)),
        }
    }

    // 2. 已安装并启用的插件。
    if let Some(root) = plugins_root
        && let Ok(manager) = PluginManager::load(root.to_path_buf())
    {
        for (pid, entry) in manager.list_installed() {
            let name = pid.name().to_string();
            if !enabled.contains(&name) || disabled.contains(&name) || seen.contains(&name) {
                continue;
            }
            // 修复原因/依据：entry.checksum_sha256 记录的是安装期归档摘要而非运行时 .wasm 摘要；
            // 未经 Ed25519 验签不得直接晋升 TrustTier::Official 绕过 require_signature 与未签名确认门禁。
            let tier = TrustTier::Community;
            match load_single_desktop_plugin(
                &name,
                &entry.version,
                &entry.install_path,
                tier,
                trusted_keys_hex,
            ) {
                Ok(Some(mut loaded)) => {
                    if loaded.signature_verified && loaded.trust_tier == TrustTier::Community {
                        loaded.trust_tier = TrustTier::Verified;
                    }
                    seen.insert(loaded.plugin_id.clone());
                    out.themes.extend(loaded.themes.clone());
                    out.locales.extend(loaded.locales.clone());
                    out.plugins.push(loaded);
                }
                Ok(None) => {}
                Err(e) => out.errors.push((name, e)),
            }
        }
    }

    out.plugins.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
    out
}
