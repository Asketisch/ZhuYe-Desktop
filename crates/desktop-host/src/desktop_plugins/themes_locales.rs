//! 桌面插件主题色板（`themes/*.toml`）与语言包（`locales/*.json`）解析与安全校验。

use std::collections::BTreeMap;
use std::path::Path;

use zhuye_plugin_api::{
    LoadedLocalePack, LoadedThemePack, LocaleContribution, MAX_LOCALE_FILE_BYTES,
    MAX_THEME_FILE_BYTES, ThemeContribution, ThemePaletteFile,
};

const MAX_LOCALE_ENTRIES: usize = 10_000;

/// 校验并读取单个插件主题 TOML 文件（拦截超限体积、符号链接逃逸与非法十六进制色值）。
pub(crate) fn load_theme_pack(
    plugin_id: &str,
    canon_root: &Path,
    spec: &ThemeContribution,
) -> Result<LoadedThemePack, String> {
    let path = super::loader::resolve_safe_plugin_file(canon_root, &spec.path)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("读取主题元信息失败: {e}"))?;
    if meta.len() > MAX_THEME_FILE_BYTES {
        return Err(format!(
            "主题文件过大（{} > {MAX_THEME_FILE_BYTES} 字节）: {}",
            meta.len(),
            spec.path
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("读取主题文件失败: {e}"))?;
    let mut palette: ThemePaletteFile =
        toml::from_str(&raw).map_err(|e| format!("解析主题 {} 失败: {e}", spec.path))?;
    palette.appearance = spec.appearance;
    for (slot, val) in &palette.colors {
        if !is_valid_hex_color(val) {
            return Err(format!(
                "主题 {} 槽位 '{slot}' 含非法十六进制色值: '{val}'",
                spec.id
            ));
        }
    }
    Ok(LoadedThemePack {
        full_id: format!("ext:{plugin_id}:{}", spec.id),
        plugin_id: plugin_id.to_string(),
        theme_id: spec.id.clone(),
        label: spec.label.clone(),
        palette,
    })
}

/// 校验并读取单个插件语言包 JSON 文件（限制 2 MiB 与 10,000 条词项，防内存放大）。
pub(crate) fn load_locale_pack(
    plugin_id: &str,
    canon_root: &Path,
    spec: &LocaleContribution,
) -> Result<LoadedLocalePack, String> {
    let path = super::loader::resolve_safe_plugin_file(canon_root, &spec.path)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("读取语言包元信息失败: {e}"))?;
    if meta.len() > MAX_LOCALE_FILE_BYTES {
        return Err(format!(
            "语言包文件过大（{} > {MAX_LOCALE_FILE_BYTES} 字节）: {}",
            meta.len(),
            spec.path
        ));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("读取语言包失败: {e}"))?;
    let entries: BTreeMap<String, String> =
        serde_json::from_str(&raw).map_err(|e| format!("解析语言包 {} 失败: {e}", spec.path))?;
    if entries.len() > MAX_LOCALE_ENTRIES {
        return Err(format!(
            "语言包词条过多（{} > {MAX_LOCALE_ENTRIES}）: {}",
            entries.len(),
            spec.path
        ));
    }
    Ok(LoadedLocalePack {
        plugin_id: plugin_id.to_string(),
        code: spec.code.clone(),
        label: spec.label.clone(),
        is_overlay: spec.is_overlay,
        entries,
    })
}

/// 校验 `#RGB` / `#RRGGBB` / `#RRGGBBAA` 格式。
pub(crate) fn is_valid_hex_color(raw: &str) -> bool {
    let Some(hex) = raw.trim().strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit())
}
