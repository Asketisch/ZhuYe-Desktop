//! 编译期生成的多语言静态字典表（由 84 个领域命名空间合并，二分检索零启动开销）。

include!(concat!(env!("OUT_DIR"), "/i18n_catalog.rs"));

/// 编译期静态多语言字典视图（零运行期 JSON 解析与堆分配）。
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticCatalog;

impl StaticCatalog {
    /// 条目总数。
    pub const fn len(&self) -> usize {
        ENTRIES.len()
    }

    /// 字典是否为空。
    pub const fn is_empty(&self) -> bool {
        ENTRIES.is_empty()
    }

    /// 二分查找指定键值（O(log N) 零分配）。
    pub fn get(&self, key: &str) -> Option<&'static LocaleEntry> {
        ENTRIES
            .binary_search_by_key(&key, |(k, _)| *k)
            .ok()
            .map(|idx| &ENTRIES[idx].1)
    }

    /// 迭代所有已排序的多语言键。
    pub fn keys(&self) -> impl Iterator<Item = &'static str> {
        ENTRIES.iter().map(|(k, _)| *k)
    }
}

static CATALOG: StaticCatalog = StaticCatalog;

/// 获取全局静态多语言字典（零启动初始化开销）。
pub fn catalog() -> &'static StaticCatalog {
    &CATALOG
}

/// 按键检索多语言条目。
pub fn lookup_entry(key: &str) -> Option<&'static LocaleEntry> {
    CATALOG.get(key)
}
