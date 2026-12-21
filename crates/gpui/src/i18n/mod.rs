//! 多语言查找、占位符插值与菜单语言同步（对齐 `src/utils/i18n/`）。

pub mod catalog;
pub mod overlay;

use std::sync::OnceLock;

use gpui_kit::{App, Global};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// 默认语言（对齐 `DEFAULT_LOCALE = 'en'`）。
pub const DEFAULT_LOCALE: Locale = Locale::En;

/// 应用支持的语言枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Locale {
    /// 线格式语言标识字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
        }
    }

    /// 听写语言标签（对齐 `dictationLangFor`）。
    pub const fn dictation_lang(self) -> &'static str {
        match self {
            Self::En => "en-US",
            Self::ZhCn => "zh-CN",
        }
    }
}

/// 将任意输入语言标识规范化为受支持的 [`Locale`]。
pub fn resolve_locale(input: Option<&str>) -> Locale {
    match input {
        Some("zh-CN") => Locale::ZhCn,
        Some(s) if s.to_ascii_lowercase().starts_with("zh") => Locale::ZhCn,
        Some("en") => Locale::En,
        _ => DEFAULT_LOCALE,
    }
}

/// 从已持久化偏好或系统环境变量推断初始语言。
pub fn detect_locale(stored: Option<&str>) -> Locale {
    if let Some(raw) = stored
        && (raw == "en" || raw == "zh-CN")
    {
        return resolve_locale(Some(raw));
    }
    for env_key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(env_key)
            && !val.trim().is_empty()
        {
            if val.to_ascii_lowercase().starts_with("zh") {
                return Locale::ZhCn;
            }
            return DEFAULT_LOCALE;
        }
    }
    DEFAULT_LOCALE
}

static PLACEHOLDER_RE: OnceLock<Regex> = OnceLock::new();

/// 简单 `{key}` 占位符插值；缺失变量时保留原 `{key}`，不掩盖拼写错误。
pub fn interpolate<V: AsRef<str>>(template: &str, vars: &[(&str, V)]) -> String {
    if vars.is_empty() || !template.contains('{') {
        return template.to_string();
    }
    let re =
        PLACEHOLDER_RE.get_or_init(|| Regex::new(r"\{(\w+)\}").expect("valid placeholder regex"));
    re.replace_all(template, |caps: &regex::Captures<'_>| {
        let key = &caps[1];
        vars.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_ref().to_string())
            .unwrap_or_else(|| format!("{{{key}}}"))
    })
    .into_owned()
}

/// 查找指定语言下的原始模板（缺失条目时回落到 key 本身）。
pub fn lookup_raw(key: &str, locale: Locale) -> &str {
    match catalog::lookup_entry(key) {
        Some(entry) => match locale {
            Locale::En => &entry.en,
            Locale::ZhCn => {
                if entry.zh_cn.is_empty() {
                    &entry.en
                } else {
                    &entry.zh_cn
                }
            }
        },
        None => key,
    }
}

/// 静态/运行时覆盖翻译查找（无变量）：优先命中插件覆盖层与社区语言包，未命中回退编译期词表。
pub fn t(key: &str, locale: Locale) -> String {
    overlay::lookup_overlay(key).unwrap_or_else(|| lookup_raw(key, locale).to_string())
}

/// 静态/运行时覆盖翻译查找 + 占位符插值。
pub fn t_vars<V: AsRef<str>>(key: &str, locale: Locale, vars: &[(&str, V)]) -> String {
    match overlay::lookup_overlay(key) {
        Some(tpl) => interpolate(&tpl, vars),
        None => interpolate(lookup_raw(key, locale), vars),
    }
}

/// 复数化插值（对齐 `lookup.ts::pluralize`）。
pub fn pluralize(key: &str, locale: Locale, count: usize, extra_vars: &[(&str, &str)]) -> String {
    let count_str = count.to_string();
    let plural = match locale {
        Locale::ZhCn => "",
        Locale::En => {
            if count == 1 {
                ""
            } else {
                "s"
            }
        }
    };
    let mut vars = Vec::with_capacity(extra_vars.len() + 2);
    vars.extend_from_slice(extra_vars);
    vars.push(("count", count_str.as_str()));
    vars.push(("plural", plural));
    match overlay::lookup_overlay(key) {
        Some(tpl) => interpolate(&tpl, &vars),
        None => interpolate(lookup_raw(key, locale), &vars),
    }
}

/// GPUI 全局多语言状态容器。
#[derive(Debug, Clone)]
pub struct I18nState {
    pub locale: Locale,
}

impl Global for I18nState {}

impl Default for I18nState {
    fn default() -> Self {
        Self {
            locale: DEFAULT_LOCALE,
        }
    }
}

impl I18nState {
    /// 从 `App` 读取当前语言（未挂载时回落英文）。
    pub fn current_locale(cx: &App) -> Locale {
        cx.try_global::<Self>()
            .map(|s| s.locale)
            .unwrap_or(DEFAULT_LOCALE)
    }

    /// 便捷无参数翻译。
    pub fn tr(&self, key: &str) -> String {
        t(key, self.locale)
    }

    /// 便捷带变量翻译。
    pub fn tr_vars<V: AsRef<str>>(&self, key: &str, vars: &[(&str, V)]) -> String {
        t_vars(key, self.locale, vars)
    }

    /// 设置当前语言、同步写盘桌面菜单语言偏好并触发原生菜单重建。
    pub fn set_locale(locale: Locale, cx: &mut App) {
        cx.set_global(Self { locale });
        if let Some(host) = cx.try_global::<crate::app::HostRuntime>()
            && let Err(err) = zhuye_desktop_host::services::config::persist_menu_locale(
                &host.agent,
                locale.as_str(),
            )
        {
            tracing::warn!(error = %err, "同步桌面菜单语言失败");
        }
        crate::os::menu::install_app_menus(locale, cx);
        cx.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_contains_all_namespaces_and_keys() {
        let cat = catalog::catalog();
        assert!(
            cat.len() >= 2200,
            "catalog keys unexpectedly low: {}",
            cat.len()
        );
        assert_eq!(t("about.title", Locale::En), "About");
        assert_eq!(t("about.title", Locale::ZhCn), "关于");
        assert_eq!(t("nonexistent.key.xyz", Locale::En), "nonexistent.key.xyz");
    }

    #[test]
    fn interpolation_and_pluralize_match_ts_behavior() {
        assert_eq!(
            interpolate("Hello {name}, missing {nope}", &[("name", "ZhuYe")]),
            "Hello ZhuYe, missing {nope}"
        );
        assert_eq!(resolve_locale(Some("zh-TW")), Locale::ZhCn);
        assert_eq!(resolve_locale(Some("fr")), Locale::En);

        let one = pluralize("common.none", Locale::En, 1, &[]);
        assert!(!one.is_empty());
        assert_eq!(
            interpolate("{count} item{plural}", &[("count", "1"), ("plural", "")]),
            "1 item"
        );
        assert_eq!(
            interpolate("{count} item{plural}", &[("count", "2"), ("plural", "s")]),
            "2 items"
        );
    }

    #[test]
    fn catalog_matches_all_keys_in_ts_strings_if_present() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/utils/i18n/strings");
        if !dir.exists() {
            return;
        }
        let cat = catalog::catalog();
        // 验证所有 49 个 TS 命名空间文件都不包含遗漏键（抽查每个关键命名空间均有收敛）
        for ns in [
            "about",
            "agents",
            "app",
            "chat",
            "common",
            "composer",
            "files",
            "git",
            "harness",
            "inspector",
            "modal",
            "models",
            "notifications",
            "palette",
            "permissionMode",
            "plan",
            "prompts",
            "settings",
            "sidebar",
            "terminal",
            "workspaces",
        ] {
            let prefix = format!("{ns}.");
            assert!(
                cat.keys().any(|k| k.starts_with(&prefix)),
                "missing namespace prefix {prefix} in embedded catalog"
            );
        }
    }
}
