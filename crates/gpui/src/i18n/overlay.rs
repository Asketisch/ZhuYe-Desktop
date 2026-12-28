//! 运行时语言包与翻译覆盖层（零破坏叠加在编译期静态 `StaticCatalog` 之上）。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use zhuye_plugin_api::LoadedLocalePack;

/// 快路径标志：无任何激活覆盖词条时避免每次 `t()` 无条件争用 `RwLock`。
static HAS_OVERLAY: AtomicBool = AtomicBool::new(false);

/// 进程级运行时语言覆盖快照（`t()` / `t_vars()` 无 `App` 引用也可安全只读查找）。
#[derive(Debug, Default)]
struct OverlayStore {
    active_code: Option<String>,
    packs: Vec<LoadedLocalePack>,
    /// 针对当前生效语言预合并的键值覆盖表（O(log N) 查询，切换语言或刷新插件时一次性构建）。
    merged: BTreeMap<String, String>,
}

fn overlay_cell() -> &'static RwLock<OverlayStore> {
    static CELL: std::sync::OnceLock<RwLock<OverlayStore>> = std::sync::OnceLock::new();
    CELL.get_or_init(|| RwLock::new(OverlayStore::default()))
}

fn rebuild_merged(store: &mut OverlayStore) {
    store.merged.clear();
    let active = store.active_code.as_deref();
    // 先铺独立社区语言包，再铺 `is_overlay == true` 覆盖层，保证局部定制优先级最高。
    for pass_overlay in [false, true] {
        for pack in &store.packs {
            if pack.is_overlay != pass_overlay {
                continue;
            }
            if active.is_some_and(|code| code.eq_ignore_ascii_case(&pack.code)) {
                for (k, v) in &pack.entries {
                    store.merged.insert(k.clone(), v.clone());
                }
            }
        }
    }
    // 任意 `ext:<plugin_id>:*` 命名空间词条默认注入，方便插件视图多语言渲染。
    for pack in &store.packs {
        let prefix = format!("ext:{}:", pack.plugin_id);
        for (k, v) in &pack.entries {
            if k.starts_with(&prefix) {
                if active.is_some_and(|code| code.eq_ignore_ascii_case(&pack.code)) {
                    store.merged.insert(k.clone(), v.clone());
                } else {
                    store.merged.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
        }
    }
    HAS_OVERLAY.store(!store.merged.is_empty(), Ordering::Release);
}

/// 刷新插件提供的全部语言包与覆盖层。
pub fn set_plugin_locale_packs(packs: Vec<LoadedLocalePack>) {
    if let Ok(mut guard) = overlay_cell().write() {
        guard.packs = packs;
        rebuild_merged(&mut guard);
    }
}

/// 切换运行时语言代码（如 `"ja"` / `"ko"` / `"zh-TW"`；设为 `None` 回落内置双语）。
pub fn set_active_locale_code(code: Option<String>) {
    if let Ok(mut guard) = overlay_cell().write() {
        guard.active_code = code;
        rebuild_merged(&mut guard);
    }
}

/// 返回当前生效的自定义语言代码。
pub fn active_locale_code() -> Option<String> {
    overlay_cell()
        .read()
        .ok()
        .and_then(|g| g.active_code.clone())
}

/// 枚举已注册社区语言包选项 `(code, label)`（用于设置页语言下拉列表去重展示）。
pub fn list_community_locales() -> Vec<(String, String)> {
    let Ok(guard) = overlay_cell().read() else {
        return Vec::new();
    };
    let mut map = BTreeMap::new();
    for pack in &guard.packs {
        if !pack.is_overlay {
            map.entry(pack.code.clone())
                .or_insert_with(|| pack.label.clone());
        }
    }
    map.into_iter().collect()
}

/// 在运行时覆盖层查找指定键（命中返回拥有克隆 `String`，未命中回退编译期静态表）。
pub fn lookup_overlay(key: &str) -> Option<String> {
    if !HAS_OVERLAY.load(Ordering::Acquire) {
        return None;
    }
    overlay_cell()
        .read()
        .ok()
        .and_then(|g| g.merged.get(key).cloned())
}

/// 读取当前覆盖快照供单测或诊断查看。
pub fn overlay_entry_count() -> Arc<usize> {
    let len = overlay_cell().read().map_or(0, |g| g.merged.len());
    Arc::new(len)
}
