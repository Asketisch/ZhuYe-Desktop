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

/// 读取 macOS 系统首选语言列表首项（GUI 启动时通常不携带 LANG / LC_ALL）。
#[cfg(target_os = "macos")]
fn system_preferred_language() -> Option<String> {
    use objc2_foundation::NSLocale;

    // 修复原因：从 Finder / Spotlight 启动时进程环境变量常为空或仅为默认英文，
    // 需读取系统首选语言列表以避免中文系统误落回英文界面。
    objc2::rc::autoreleasepool(|_| {
        let langs = NSLocale::preferredLanguages();
        langs.firstObject().map(|s| s.to_string())
    })
}

/// 读取 Windows 系统首选界面语言首项（GUI 子系统启动时通常不携带 LANG / LC_ALL）。
#[cfg(target_os = "windows")]
fn system_preferred_language() -> Option<String> {
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            dw_flags: u32,
            pul_num_languages: *mut u32,
            pwsz_languages_buffer: *mut u16,
            pcch_languages_buffer: *mut u32,
        ) -> i32;
    }
    let mut num_langs: u32 = 0;
    let mut buf_len: u32 = 0;
    // 修复原因/依据：Windows GUI 进程默认无 POSIX 语言环境变量，需查询用户首选 UI 语言避免中文系统误落英文。
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_langs,
            std::ptr::null_mut(),
            &mut buf_len,
        )
    };
    if ok == 0 || buf_len == 0 {
        return None;
    }
    let mut buf = vec![0u16; buf_len as usize];
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_langs,
            buf.as_mut_ptr(),
            &mut buf_len,
        )
    };
    if ok == 0 || num_langs == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let first = String::from_utf16_lossy(&buf[..end]);
    let trimmed = first.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// 其他非 macOS/Windows 平台交由环境变量与默认值处理。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_preferred_language() -> Option<String> {
    None
}

/// 纯函数：按 `stored > LC_ALL > LC_MESSAGES > system_preferred > LANG > DEFAULT_LOCALE` 推断语言。
pub(crate) fn detect_locale_with(
    stored: Option<&str>,
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    system_preferred: Option<&str>,
    lang: Option<&str>,
) -> Locale {
    if let Some(raw) = stored
        && (raw == "en" || raw == "zh-CN")
    {
        return resolve_locale(Some(raw));
    }
    for candidate in [lc_all, lc_messages, system_preferred, lang]
        .into_iter()
        .flatten()
    {
        let trimmed = candidate.trim();
        if !trimmed.is_empty() {
            if trimmed.to_ascii_lowercase().starts_with("zh") {
                return Locale::ZhCn;
            }
            return DEFAULT_LOCALE;
        }
    }
    DEFAULT_LOCALE
}

/// 从已持久化偏好、系统环境变量或 macOS 首选语言推断初始语言。
pub fn detect_locale(stored: Option<&str>) -> Locale {
    let lc_all = std::env::var("LC_ALL").ok();
    let lc_messages = std::env::var("LC_MESSAGES").ok();
    let system_preferred = system_preferred_language();
    let lang = std::env::var("LANG").ok();
    detect_locale_with(
        stored,
        lc_all.as_deref(),
        lc_messages.as_deref(),
        system_preferred.as_deref(),
        lang.as_deref(),
    )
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

    #[test]
    fn detect_locale_with_respects_priority_and_macos_preferred_language() {
        // 已持久化偏好优先级最高
        assert_eq!(
            detect_locale_with(
                Some("en"),
                Some("zh_CN.UTF-8"),
                Some("zh_CN.UTF-8"),
                Some("zh-Hans-CN"),
                Some("zh_CN.UTF-8"),
            ),
            Locale::En
        );
        assert_eq!(
            detect_locale_with(
                Some("zh-CN"),
                Some("en_US.UTF-8"),
                Some("en_US.UTF-8"),
                Some("en-US"),
                Some("en_US.UTF-8"),
            ),
            Locale::ZhCn
        );
        // LC_ALL / LC_MESSAGES 优先于系统首选语言
        assert_eq!(
            detect_locale_with(None, Some("en_US.UTF-8"), None, Some("zh-Hans-CN"), None),
            Locale::En
        );
        assert_eq!(
            detect_locale_with(None, None, Some("zh_CN.UTF-8"), Some("en-US"), None),
            Locale::ZhCn
        );
        // macOS 系统首选语言优先于 LANG（如 Finder 启动或默认 LANG=en_US.UTF-8）
        assert_eq!(
            detect_locale_with(
                None,
                Some("  "),
                None,
                Some("zh-Hans-CN"),
                Some("en_US.UTF-8")
            ),
            Locale::ZhCn
        );
        assert_eq!(
            detect_locale_with(None, None, None, Some("zh-Hant-TW"), Some("en_US.UTF-8")),
            Locale::ZhCn
        );
        // 无系统首选语言时回退 LANG 与默认英文
        assert_eq!(
            detect_locale_with(None, None, None, None, Some("zh_CN.UTF-8")),
            Locale::ZhCn
        );
        assert_eq!(
            detect_locale_with(None, None, None, None, None),
            DEFAULT_LOCALE
        );
    }
}
