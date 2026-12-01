//! 编译期嵌入的多语言字典表（由 49 个领域命名空间合并而成）。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// 单条多语言文案条目（英文 + 简体中文）。
#[derive(Debug, Clone, Deserialize)]
pub struct LocaleEntry {
    pub en: String,
    #[serde(rename = "zh-CN")]
    pub zh_cn: String,
}

static CATALOG: OnceLock<HashMap<String, LocaleEntry>> = OnceLock::new();

/// 获取全局静态多语言字典（首次访问解析 `locales/strings.json`）。
pub fn catalog() -> &'static HashMap<String, LocaleEntry> {
    CATALOG.get_or_init(|| {
        let raw = include_str!("../../locales/strings.json");
        serde_json::from_str(raw).expect("embedded locales/strings.json must be valid")
    })
}

/// 按键检索多语言条目。
pub fn lookup_entry(key: &str) -> Option<&'static LocaleEntry> {
    catalog().get(key)
}
