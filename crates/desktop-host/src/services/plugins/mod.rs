//! 插件斜杠命令、已安装插件启停/卸载/安装、内置门控插件与插件市场目录服务（UI 无关）。

pub mod builtin_seed;
pub mod bundled;
mod bundled_catalog;
mod disk_lock;
pub mod marketplace_discover;
pub mod marketplace_ops;
pub mod model_downloader;
pub mod release_catalog;
mod release_checksums;
pub mod release_installer;
pub mod remote_connect;
#[cfg(test)]
mod remote_connect_tests;
pub mod ui_hints;
mod upstream_catalog;
pub mod visibility;
pub use builtin_seed::{BUNDLED_PLUGINS_DIR_ENV, SeedOutcome, seed_bundled_plugins_for_agent};
pub use bundled::{
    BundledPluginInfo, DiskPluginConfigEntry, ModelRoutingConfig, PluginProfile,
    PluginUserConfigField, PluginsConfiguredEvent, TierBindingsConfig, bundled_plugin_default_on,
    bundled_plugin_enabled, bundled_plugin_enabled_with_profile, get_plugin_profile,
    list_bundled_plugins, list_disk_plugin_configs, plugin_capabilities_snapshot, query_plugins,
    save_plugin_config, set_plugin_profile,
};
pub use marketplace_discover::{DiscoveredMarketplaceInfo, discover_plugin_marketplaces};
pub use marketplace_ops::{
    AddMarketplaceKind, add_marketplace, install_plugin_archive, refresh_marketplace,
    remove_marketplace,
};
pub use model_downloader::{
    LFM_LICENSE_NOTICE, LfmDownloadOutcome, LfmModelPreset, LocalModelFileInfo,
    download_lfm_model_and_bind, list_lfm_model_presets, probe_local_models,
};
pub use release_catalog::{
    OfficialPluginCatalogSnapshot, OfficialPluginEntry, fetch_official_plugin_catalog,
};
pub use release_installer::{
    PluginInstallOutcome, PluginInstallRequest, download_and_install_release_plugin,
};
pub use remote_connect::{
    RemoteConnectStatusSnapshot, download_and_install_remote_connect, install_remote_connect_local,
    remote_connect_status,
};
pub use ui_hints::{
    PluginUiHintInfo, SpillArtifactInfo, ask_btw_side_question, list_plugin_ui_hints,
    list_session_spills, run_arena_compare, submit_arena_vote,
};
pub use visibility::{is_plugin_active, list_active_plugin_names};

use serde::{Deserialize, Serialize};
pub use zhuye_plugin::PluginScope;
use zhuye_plugin::{MarketplaceName, PluginId, PluginManager};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 单个插件斜杠命令展示信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginCommandInfo {
    pub name: String,
    pub description: Option<String>,
}

/// 已安装插件条目（含运行态快照）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub scope: String,
    pub install_path: String,
    pub installed_at: String,
    pub enabled: bool,
    pub runtime: Option<zhuye_protocol::PluginLoadedEvent>,
    pub git_commit_sha: Option<String>,
    /// 插件 `bin/` 目录下探测到的多架构子目录（或 `"flat"`），纯脚本/提示词插件为空。
    #[serde(default)]
    pub bin_targets: Vec<String>,
    /// `bin/` 布局是否匹配当前宿主系统与 CPU 架构（纯脚本/提示词插件恒为 `true`）。
    #[serde(default = "default_host_bin_compatible")]
    pub host_bin_compatible: bool,
}

fn default_host_bin_compatible() -> bool {
    true
}

/// 已配置 marketplace 条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplaceInfo {
    pub name: String,
    pub source: String,
    pub install_location: String,
    pub auto_update: bool,
}

/// 市场内可安装的插件条目。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketplacePluginInfo {
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub source: String,
}

/// 取当前会话已挂载插件的能力快照。
pub(crate) async fn plugin_capabilities(
    agent: &MinimalAgent,
) -> Vec<(
    zhuye_plugin::PluginId,
    zhuye_plugin::capabilities::LoadedPlugin,
)> {
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    let Some(rt) = guard.as_ref() else {
        return Vec::new();
    };
    rt.capabilities()
        .iter()
        .map(|(id, caps)| (id.clone(), caps.clone()))
        .collect()
}

/// 列出当前插件运行时提供的斜杠命令（未绑定会话前兜底扫描用户 commands 目录）。
pub async fn list_plugin_commands(agent: &MinimalAgent) -> Vec<PluginCommandInfo> {
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    if let Some(loaded) = guard.as_ref() {
        return loaded
            .commands()
            .list()
            .into_iter()
            .map(|c| PluginCommandInfo {
                name: c.name,
                description: c.description,
            })
            .collect();
    }
    drop(guard);
    let registry = zhuye_plugin::CommandRegistry::new();
    let dirs = crate::state::plugins::user_command_dirs(&agent.workspace());
    registry.register_user_dirs(&dirs);
    registry
        .list()
        .into_iter()
        .map(|c| PluginCommandInfo {
            name: c.name,
            description: c.description,
        })
        .collect()
}

pub(super) async fn plugin_disk_lock() -> disk_lock::PluginDiskGuard {
    disk_lock::acquire_plugin_disk_lock().await
}

/// 列出已安装插件及启用状态。
pub async fn list_plugins(agent: &MinimalAgent) -> HostResult<Vec<PluginInfo>> {
    let _config = agent.inner.config_write_lock.lock().await;
    let _transition = agent.lock_session_transition().await;
    let _mount = agent.inner.plugin_mount_lock.lock().await;
    let _disk = plugin_disk_lock().await;
    let context = agent.inner.plugin_runtime_context.lock().clone();
    let current = agent.current_thread();
    let loaded = if let Some(context) = context.filter(|context| {
        context
            .owner
            .upgrade()
            .zip(current.as_ref())
            .is_some_and(|(owner, current)| {
                std::sync::Arc::ptr_eq(&owner, current) && !owner.cancel_token().is_cancelled()
            })
    }) {
        context.status.snapshot().await.map_err(HostError::from)?
    } else {
        Default::default()
    };
    let enabled: std::collections::HashSet<String> = agent
        .inner
        .cfg
        .read()
        .plugins
        .enabled_plugins
        .iter()
        .filter_map(|id| PluginId::parse_user_input(id).ok().map(|id| id.to_string()))
        .collect();
    let manager = load_plugin_manager()?;
    Ok(manager
        .list_with_enabled(&enabled)
        .into_iter()
        .map(|(id, entry, is_enabled)| {
            let (bin_targets, host_bin_compatible) =
                upstream_catalog::inspect_installed_bin_layout(&entry.install_path);
            PluginInfo {
                id: id.as_str().to_string(),
                version: entry.version,
                scope: scope_str(entry.scope).to_string(),
                install_path: entry.install_path.display().to_string(),
                installed_at: entry.installed_at.to_rfc3339(),
                enabled: is_enabled,
                runtime: loaded
                    .get(id.as_str())
                    .filter(|info| info.scope == scope_str(entry.scope))
                    .cloned(),
                git_commit_sha: entry.git_commit_sha,
                bin_targets,
                host_bin_compatible,
            }
        })
        .collect())
}

/// 列出已注册（`known_marketplaces.json` 与配置文件 `[plugins.marketplaces]` 合并）的插件市场源。
pub fn list_marketplaces(agent: &MinimalAgent) -> Vec<MarketplaceInfo> {
    let mut by_name: std::collections::BTreeMap<String, MarketplaceInfo> =
        std::collections::BTreeMap::new();
    let cfg = agent.inner.cfg.read().clone();
    for (name, m) in &cfg.plugins.marketplaces {
        let install_location = m
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .or_else(|| m.url.clone())
            .or_else(|| m.repo.clone())
            .unwrap_or_default();
        by_name.insert(
            name.clone(),
            MarketplaceInfo {
                name: name.clone(),
                source: marketplace_kind_str(m.kind).to_string(),
                install_location,
                auto_update: m.auto_update,
            },
        );
    }
    if let Ok(known) = load_known_marketplaces() {
        for (mkt, entry) in known.marketplaces {
            let (source, detail) = match &entry.source {
                zhuye_plugin::MarketplaceSource::Github { repo, .. } => ("github", repo.clone()),
                zhuye_plugin::MarketplaceSource::Git { url, .. } => ("git", url.clone()),
                zhuye_plugin::MarketplaceSource::Url { url, .. } => ("url", url.clone()),
                zhuye_plugin::MarketplaceSource::File { path } => {
                    ("file", path.display().to_string())
                }
                zhuye_plugin::MarketplaceSource::Directory { path } => {
                    ("directory", path.display().to_string())
                }
            };
            by_name.insert(
                mkt.as_str().to_string(),
                MarketplaceInfo {
                    name: mkt.as_str().to_string(),
                    source: source.to_string(),
                    install_location: detail,
                    auto_update: entry.auto_update,
                },
            );
        }
    }
    by_name.into_values().collect()
}

/// 启用或停用指定插件（含内置门控插件与磁盘插件）并触发实时重载。
pub async fn toggle_plugin(agent: &MinimalAgent, id: String, enabled: bool) -> HostResult<()> {
    let bare_input = id.split('@').next().unwrap_or(&id).trim().to_string();
    let is_bundled = zhuye_plugin::is_bundled_plugin(&bare_input);
    let canonical_id = if is_bundled {
        bare_input.clone()
    } else {
        PluginId::parse_user_input(&id)
            .map(|parsed| parsed.to_string())
            .unwrap_or(id)
    };
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::Strict,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            let matches_id = |value: &String| -> bool {
                if is_bundled {
                    return value.split('@').next() == Some(bare_input.as_str());
                }
                match PluginId::parse_user_input(value) {
                    Ok(parsed) => parsed.as_str() == canonical_id,
                    Err(_) => value == &canonical_id,
                }
            };
            let had = cfg.plugins.enabled_plugins.iter().any(matches_id);
            let enabled_changed = if enabled && !had {
                cfg.plugins.enabled_plugins.push(canonical_id.clone());
                true
            } else if !enabled && had {
                cfg.plugins.enabled_plugins.retain(|v| !matches_id(v));
                true
            } else {
                false
            };
            let before_disabled = cfg.plugins.disabled_plugins.len();
            if enabled {
                cfg.plugins.disabled_plugins.retain(|v| !matches_id(v));
            } else if is_bundled && !cfg.plugins.disabled_plugins.iter().any(matches_id) {
                cfg.plugins.disabled_plugins.push(canonical_id);
            }
            let disabled_changed = cfg.plugins.disabled_plugins.len() != before_disabled;
            if !enabled_changed && !disabled_changed {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    if bare_input == crate::remote_ext::REMOTE_PLUGIN_NAME {
        if enabled {
            remote_connect::sync_remote_connect_config_from_plugin(agent);
        }
        let _ = crate::remote_ext::sync_extension_state(agent).await;
    }
    let _ = crate::services::desktop_plugins::refresh_desktop_plugins(agent);
    Ok(())
}

/// 卸载指定插件并刷新运行时能力。
pub async fn uninstall_plugin(
    agent: &MinimalAgent,
    id: &str,
    scope: PluginScope,
) -> HostResult<()> {
    let plugin_id = PluginId::parse_user_input(id).map_err(|e| HostError {
        msg: format!("invalid plugin id: {e}"),
    })?;
    let is_remote_ext = plugin_id.name() == crate::remote_ext::REMOTE_PLUGIN_NAME;
    if is_remote_ext {
        crate::remote_ext::stop_sidecar(agent).await;
    }
    {
        let _config_write = agent.inner.config_write_lock.lock().await;
        let _mount = agent.inner.plugin_mount_lock.lock().await;
        let _disk = plugin_disk_lock().await;
        let mut manager = load_plugin_manager()?;
        manager
            .uninstall(&plugin_id, scope)
            .map_err(|e| HostError {
                msg: format!("uninstall plugin failed: {e}"),
            })?;
        manager.save().map_err(|e| HostError {
            msg: format!("save plugin state failed: {e}"),
        })?;
        crate::state::plugins::refresh_installed_plugins(agent)
            .await
            .map_err(|e| HostError {
                msg: format!("plugin uninstalled, but runtime refresh failed: {e:#}"),
            })?;
    }
    let _ = toggle_plugin(agent, id.to_string(), false).await;
    crate::services::desktop_plugins::clear_desktop_plugin_data(agent, plugin_id.name());
    let _ = crate::services::desktop_plugins::refresh_desktop_plugins(agent);
    Ok(())
}

/// 从本地目录或归档包（`.tar.gz`/`.tgz`/`.zip`）安装插件并刷新运行时。
pub async fn install_plugin(
    agent: &MinimalAgent,
    path: &str,
    marketplace: &str,
    scope: PluginScope,
) -> HostResult<()> {
    install_plugin_archive(agent, std::path::Path::new(path), marketplace, scope, false)
        .await
        .map(|_| ())
}

/// 浏览指定本地/已缓存 marketplace 的插件清单。
pub fn browse_marketplace(name: &str) -> HostResult<Vec<MarketplacePluginInfo>> {
    let mkt = MarketplaceName::parse(name).map_err(|e| HostError {
        msg: format!("invalid marketplace name: {e}"),
    })?;
    let known = load_known_marketplaces()?;
    let entry = known.marketplaces.get(&mkt).ok_or_else(|| HostError {
        msg: format!("marketplace '{name}' not registered"),
    })?;
    let manifest_path = zhuye_plugin::MarketplaceManifest::find_in_dir(&entry.install_location)
        .ok_or_else(|| HostError {
            msg: format!(
                "marketplace manifest not found under {}",
                entry.install_location.display()
            ),
        })?;
    let manifest =
        zhuye_plugin::MarketplaceManifest::from_json_path(&manifest_path).map_err(|e| {
            HostError {
                msg: format!("parse marketplace manifest failed: {e}"),
            }
        })?;
    Ok(manifest
        .plugins
        .into_iter()
        .map(|p| MarketplacePluginInfo {
            name: p.manifest.name,
            description: p.manifest.description.unwrap_or_default(),
            version: p.manifest.version,
            category: p.category,
            tags: p.tags,
            source: serde_json::to_string(&p.source).unwrap_or_default(),
        })
        .collect())
}

/// 从已注册 marketplace 安装指定插件（自动解析并安装依赖）。
pub async fn install_from_marketplace(
    agent: &MinimalAgent,
    marketplace: &str,
    plugin: &str,
) -> HostResult<()> {
    let mkt = MarketplaceName::parse(marketplace).map_err(|e| HostError {
        msg: format!("invalid marketplace name: {e}"),
    })?;
    let known = load_known_marketplaces()?;
    let entry = known.marketplaces.get(&mkt).ok_or_else(|| HostError {
        msg: format!("marketplace '{marketplace}' not registered"),
    })?;
    let cache_root = entry.install_location.clone();
    let _config_write = agent.inner.config_write_lock.lock().await;
    let _mount = agent.inner.plugin_mount_lock.lock().await;
    let _disk = plugin_disk_lock().await;
    let mut manager = load_plugin_manager()?;
    let report = manager
        .install_from_marketplace(&known, &cache_root, &mkt, plugin, PluginScope::User)
        .map_err(|e| HostError {
            msg: format!("install from marketplace failed: {e}"),
        })?;
    if !report.is_success() {
        let failed: Vec<String> = report
            .failed
            .iter()
            .map(|f| format!("{}: {}", f.target, f.error))
            .collect();
        return Err(HostError {
            msg: format!("install failed: {}", failed.join("; ")),
        });
    }
    manager.save().map_err(|e| HostError {
        msg: format!("save plugin state failed: {e}"),
    })?;
    crate::state::plugins::refresh_installed_plugins(agent)
        .await
        .map_err(|e| HostError {
            msg: format!("plugin installed, but runtime refresh failed: {e:#}"),
        })?;
    Ok(())
}

fn load_plugin_manager() -> HostResult<PluginManager> {
    let root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
        msg: "no HOME dir for plugins root".into(),
    })?;
    PluginManager::load(root).map_err(|e| HostError {
        msg: format!("load plugin state failed: {e}"),
    })
}

fn load_known_marketplaces() -> HostResult<zhuye_plugin::KnownMarketplacesFile> {
    let path = zhuye_plugin::default_marketplaces_path().ok_or_else(|| HostError {
        msg: "no HOME dir for marketplaces.json".into(),
    })?;
    marketplace_ops::load_known_marketplaces_file(&path)
}

fn marketplace_kind_str(k: zhuye_config::schema::PluginMarketplaceKind) -> &'static str {
    use zhuye_config::schema::PluginMarketplaceKind::*;
    match k {
        Directory => "directory",
        File => "file",
        Github => "github",
        Url => "url",
    }
}

fn scope_str(s: PluginScope) -> &'static str {
    match s {
        PluginScope::Managed => "managed",
        PluginScope::User => "user",
        PluginScope::Project => "project",
        PluginScope::Local => "local",
    }
}
