//! 桌面端 WASM 插件宿主子系统（UI 无关）。
//!
//! 职责：
//! - 扫描已启用插件的 `desktop.toml`（Tier 0 主题/语言/静态扩展 + Tier 1 WASM 组件）；
//! - 维护权限授权门控（`PermissionGate`）、有界持久化 KV（复用 `zhuye_wasm::PluginKvStore`）、
//!   加密凭据桥（`zhuye_secrets::SecretStore`）与开发态链接（`dev-links.json`）；
//! - 维护惰性激活事件路由（`event_bus`）、日志环形缓冲与状态栏状态；
//! - 通过 `HostPlatformSink::emit_desktop_plugin_event` 向 GPUI 推送热更新快照与视图树。

pub(crate) mod dev_links;
pub(crate) mod event_bus;
pub(crate) mod host_dispatch;
pub(crate) mod host_http;
pub(crate) mod loader;
pub(crate) mod permissions;
pub(crate) mod themes_locales;
pub(crate) mod wasm_actor;
pub(crate) mod wasm_engine;

#[cfg(test)]
mod tests;

pub use wasm_engine::{WasmDesktopMetrics, wasm_desktop_metrics};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::RwLock;
use zhuye_plugin_api::{
    ConsentRequest, DesktopPluginSnapshot, DesktopUiEvent, LoadedLocalePack, LoadedThemePack,
    PluginHealthState, PluginLogEntry, PluginLogLevel, StatusItemState,
};
use zhuye_wasm::PluginKvStore;

pub(crate) use loader::LoadedDesktopPlugin;
pub(crate) use permissions::PermissionGate;

const MAX_LOG_ENTRIES: usize = 1_000;

/// 挂在 [`crate::state::MinimalAgentInner`] 上的桌面插件运行态容器。
pub(crate) struct DesktopPluginManager {
    pub(crate) plugins_root: Option<PathBuf>,
    pub(crate) permissions: PermissionGate,
    pub(crate) trust_mode: RwLock<zhuye_config::WasmTrustMode>,
    pub(crate) trusted_keys_hex: RwLock<Vec<String>>,
    pub(crate) plugins: RwLock<Vec<LoadedDesktopPlugin>>,
    pub(crate) themes: RwLock<Vec<LoadedThemePack>>,
    pub(crate) locales: RwLock<Vec<LoadedLocalePack>>,
    pub(crate) errors: RwLock<Vec<(String, String)>>,
    pub(crate) health: RwLock<HashMap<String, PluginHealthState>>,
    /// 连续调用失败计数（与 `Degraded` 解耦，避免熔断器无法达到阈值）。
    pub(crate) failure_counts: RwLock<HashMap<String, u32>>,
    pub(crate) exported_ifaces: RwLock<HashMap<String, Vec<String>>>,
    pub(crate) kv_stores: RwLock<HashMap<String, PluginKvStore>>,
    pub(crate) status_items: RwLock<BTreeMap<(String, String), StatusItemState>>,
    pub(crate) logs: RwLock<VecDeque<PluginLogEntry>>,
}

impl DesktopPluginManager {
    /// 构建全局桌面插件管理器（从 `$ZHUYE_HOME/plugins/` 加载权限状态）。
    pub(crate) fn new_global() -> Self {
        let root = zhuye_plugin::default_plugins_root();
        let permissions = PermissionGate::open(root.as_ref());
        Self {
            plugins_root: root,
            permissions,
            trust_mode: RwLock::new(zhuye_config::WasmTrustMode::Off),
            trusted_keys_hex: RwLock::new(Vec::new()),
            plugins: RwLock::new(Vec::new()),
            themes: RwLock::new(Vec::new()),
            locales: RwLock::new(Vec::new()),
            errors: RwLock::new(Vec::new()),
            health: RwLock::new(HashMap::new()),
            failure_counts: RwLock::new(HashMap::new()),
            exported_ifaces: RwLock::new(HashMap::new()),
            kv_stores: RwLock::new(HashMap::new()),
            status_items: RwLock::new(BTreeMap::new()),
            logs: RwLock::new(VecDeque::new()),
        }
    }

    /// 构建隔离测试用纯内存管理器（不读写用户真实 `$ZHUYE_HOME`）。
    pub(crate) fn new_isolated() -> Self {
        Self {
            plugins_root: None,
            permissions: PermissionGate::in_memory(),
            trust_mode: RwLock::new(zhuye_config::WasmTrustMode::Off),
            trusted_keys_hex: RwLock::new(Vec::new()),
            plugins: RwLock::new(Vec::new()),
            themes: RwLock::new(Vec::new()),
            locales: RwLock::new(Vec::new()),
            errors: RwLock::new(Vec::new()),
            health: RwLock::new(HashMap::new()),
            failure_counts: RwLock::new(HashMap::new()),
            exported_ifaces: RwLock::new(HashMap::new()),
            kv_stores: RwLock::new(HashMap::new()),
            status_items: RwLock::new(BTreeMap::new()),
            logs: RwLock::new(VecDeque::new()),
        }
    }

    /// 将最新 `[plugins.wasm]` 签名信任模式与公钥列表同步至桌面插件运行时。
    pub(crate) fn sync_wasm_policy(
        &self,
        mode: zhuye_config::WasmTrustMode,
        keys_hex: Vec<String>,
    ) {
        *self.trust_mode.write() = mode;
        *self.trusted_keys_hex.write() = keys_hex;
    }

    /// 按插件 ID 获取或懒打开隔离的有界持久化 `PluginKvStore`。
    pub(crate) fn kv_for(&self, plugin_id: &str) -> PluginKvStore {
        if let Some(existing) = self.kv_stores.read().get(plugin_id).cloned() {
            return existing;
        }
        let store = match &self.plugins_root {
            Some(root) => {
                let path = root.join("state").join(format!("{plugin_id}.kv.json"));
                PluginKvStore::open_persisted(path).unwrap_or_else(|_| PluginKvStore::new())
            }
            None => PluginKvStore::new(),
        };
        self.kv_stores
            .write()
            .entry(plugin_id.to_string())
            .or_insert_with(|| store.clone())
            .clone()
    }

    /// 删除指定插件的持久化 KV 状态文件并清空内存句柄。
    pub(crate) fn clear_kv(&self, plugin_id: &str) {
        self.kv_stores.write().remove(plugin_id);
        if let Some(ref root) = self.plugins_root {
            let path = root.join("state").join(format!("{plugin_id}.kv.json"));
            let _ = std::fs::remove_file(path);
        }
    }

    /// 追加一条插件日志至有界环形缓冲。
    pub(crate) fn push_log(
        &self,
        plugin_id: &str,
        level: PluginLogLevel,
        message: impl Into<String>,
    ) -> PluginLogEntry {
        let entry = PluginLogEntry {
            at_ms: chrono::Utc::now().timestamp_millis(),
            plugin_id: plugin_id.to_string(),
            level,
            message: message.into(),
        };
        let mut guard = self.logs.write();
        if guard.len() >= MAX_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry.clone());
        entry
    }

    /// 重新扫描已安装插件与开发链接，返回需要通知前端弹窗授权的新请求列表。
    pub(crate) fn reload_from_disk(
        &self,
        enabled_raw: &[String],
        disabled_raw: &[String],
    ) -> Vec<ConsentRequest> {
        let dev_links = dev_links::load_dev_links(self.plugins_root.as_deref());
        let keys = self.trusted_keys_hex.read().clone();
        let outcome = loader::scan_desktop_plugins(
            self.plugins_root.as_deref(),
            enabled_raw,
            disabled_raw,
            &dev_links,
            &keys,
        );
        for (id, err) in &outcome.errors {
            self.push_log(
                id,
                PluginLogLevel::Error,
                format!("加载桌面清单失败: {err}"),
            );
        }
        let mut consent_reqs = Vec::new();
        let mut health_guard = self.health.write();
        for p in &outcome.plugins {
            let needs_consent = self.permissions.needs_consent(
                &p.plugin_id,
                &p.version,
                &p.manifest.permissions,
                p.signature_verified,
                p.wasm_path.is_some(),
                p.trust_tier,
            );
            if needs_consent {
                health_guard.insert(p.plugin_id.clone(), PluginHealthState::NeedsConsent);
                consent_reqs.push(ConsentRequest {
                    plugin_id: p.plugin_id.clone(),
                    version: p.version.clone(),
                    trust_tier: p.trust_tier,
                    signature_verified: p.signature_verified,
                    permissions: p.manifest.permissions.clone(),
                    unsigned_wasm: p.wasm_path.is_some() && !p.signature_verified,
                });
            } else {
                health_guard
                    .entry(p.plugin_id.clone())
                    .or_insert(PluginHealthState::Dormant);
            }
        }
        drop(health_guard);

        let active_ids: std::collections::HashSet<&str> = outcome
            .plugins
            .iter()
            .map(|p| p.plugin_id.as_str())
            .collect();
        // 修复原因/依据：卸载或禁用插件重载后回收残留条目，防止状态表与内存缓存持续膨胀。
        self.health
            .write()
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.failure_counts
            .write()
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.exported_ifaces
            .write()
            .retain(|id, _| active_ids.contains(id.as_str()));
        self.status_items
            .write()
            .retain(|k, _| active_ids.contains(k.0.as_str()));
        self.kv_stores
            .write()
            .retain(|id, _| active_ids.contains(id.as_str()));

        *self.plugins.write() = outcome.plugins;
        *self.themes.write() = outcome.themes;
        *self.locales.write() = outcome.locales;
        *self.errors.write() = outcome.errors;
        consent_reqs
    }

    /// 构造供前端消费的当前快照三元组。
    pub(crate) fn snapshot(
        &self,
    ) -> (
        Vec<DesktopPluginSnapshot>,
        Vec<LoadedThemePack>,
        Vec<LoadedLocalePack>,
    ) {
        let plugins_guard = self.plugins.read();
        let health_guard = self.health.read();
        let ifaces_guard = self.exported_ifaces.read();
        let snaps = plugins_guard
            .iter()
            .map(|p| {
                let kv_keys = self
                    .kv_stores
                    .read()
                    .get(&p.plugin_id)
                    .map_or(0, PluginKvStore::len);
                DesktopPluginSnapshot {
                    plugin_id: p.plugin_id.clone(),
                    version: p.version.clone(),
                    trust_tier: p.trust_tier,
                    has_wasm: p.wasm_path.is_some(),
                    health: health_guard
                        .get(&p.plugin_id)
                        .cloned()
                        .unwrap_or(PluginHealthState::Dormant),
                    contributes: p.manifest.contributes.clone(),
                    permissions: p.manifest.permissions.clone(),
                    granted_permissions: self.permissions.granted_for(&p.plugin_id),
                    signature_verified: p.signature_verified,
                    kv_keys,
                    wasm_bytes: p.wasm_bytes,
                    exported_interfaces: ifaces_guard
                        .get(&p.plugin_id)
                        .cloned()
                        .unwrap_or_default(),
                }
            })
            .collect();
        (
            snaps,
            self.themes.read().clone(),
            self.locales.read().clone(),
        )
    }

    /// 查找已加载插件副本。
    pub(crate) fn find_plugin(&self, plugin_id: &str) -> Option<LoadedDesktopPlugin> {
        self.plugins
            .read()
            .iter()
            .find(|p| p.plugin_id == plugin_id)
            .cloned()
    }

    /// 校验载荷体积（≤64 KiB）与单插件条目上限（≤32）后写入状态栏项。
    pub(crate) fn insert_status_item(
        &self,
        plugin_id: &str,
        item_id: &str,
        payload_json: &str,
    ) -> Result<StatusItemState, String> {
        if payload_json.len() > 64 * 1024 {
            return Err("StatusItemState 载荷超出 64 KiB 上限".to_string());
        }
        let state: StatusItemState = serde_json::from_str(payload_json)
            .map_err(|e| format!("解析 StatusItemState 失败: {e}"))?;
        let key = (plugin_id.to_string(), item_id.to_string());
        let mut items = self.status_items.write();
        // 修复原因/依据：限制单插件状态栏条目上限，防止恶意插件无限增键耗尽内存。
        if !items.contains_key(&key) && items.keys().filter(|(p, _)| p == plugin_id).count() >= 32 {
            return Err("状态栏条目数量超出单插件上限（32）".to_string());
        }
        items.insert(key, state.clone());
        Ok(state)
    }
}

/// 经 `HostPlatformSink` 向前端广播桌面插件事件（若当前无 sink 则静默跳过）。
pub(crate) fn emit_ui_event(agent: &crate::state::MinimalAgent, ev: DesktopUiEvent) {
    if let Some(sink) = agent.inner.platform_sink.read().clone() {
        sink.emit_desktop_plugin_event(ev);
    }
}

/// 辅助包装：克隆管理器共享引用。
pub(crate) fn manager_arc(agent: &crate::state::MinimalAgent) -> Arc<DesktopPluginManager> {
    Arc::clone(&agent.inner.desktop_plugins)
}
