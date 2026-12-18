//! 插件安装与启用状态统一判定服务，驱动桌面 UI 按插件实时显隐。
//!
//! 判定契约：
//! - 外部/可选插件（如 `kms`）：须**同时满足**已安装于 `$ZHUYE_HOME/plugins/`，且在
//!   `config.toml` 的 `[plugins].enabled_plugins` 启用、未列入 `disabled_plugins`；
//! - `remote-connect` 扩展：委托 [`crate::remote_ext::is_remote_extension_ready`]
//!   （校验启用配置、Sidecar 二进制或环境变量/测试桩就绪态）。

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use zhuye_plugin::{PluginId, PluginManager};

use crate::remote_ext::{REMOTE_PLUGIN_NAME, is_remote_extension_ready};
use crate::state::MinimalAgent;

fn bare_plugin_name(raw: &str) -> String {
    PluginId::parse_user_input(raw)
        .map(|parsed| parsed.name().to_string())
        .unwrap_or_else(|_| raw.split('@').next().unwrap_or(raw).trim().to_string())
}

fn collect_config_plugin_sets(agent: &MinimalAgent) -> (HashSet<String>, HashSet<String>) {
    let cfg = agent.inner.cfg.read();
    let enabled = cfg
        .plugins
        .enabled_plugins
        .iter()
        .map(|raw| bare_plugin_name(raw))
        .filter(|s| !s.is_empty())
        .collect();
    let disabled = cfg
        .plugins
        .disabled_plugins
        .iter()
        .map(|raw| bare_plugin_name(raw))
        .filter(|s| !s.is_empty())
        .collect();
    (enabled, disabled)
}

pub(crate) fn list_active_plugin_names_with_root(
    agent: &MinimalAgent,
    plugins_root: Option<&Path>,
) -> BTreeSet<String> {
    let (enabled, disabled) = collect_config_plugin_sets(agent);
    let mut active = BTreeSet::new();

    if let Some(root) = plugins_root
        && let Ok(manager) = PluginManager::load(root.to_path_buf())
    {
        for (id, _) in manager.list_installed() {
            let name = id.name().to_string();
            if name == REMOTE_PLUGIN_NAME {
                continue;
            }
            if enabled.contains(&name) && !disabled.contains(&name) {
                active.insert(name);
            }
        }
    }

    if is_remote_extension_ready(agent) {
        active.insert(REMOTE_PLUGIN_NAME.to_string());
    }

    active
}

pub(crate) fn is_plugin_active_with_root(
    agent: &MinimalAgent,
    name: &str,
    plugins_root: Option<&Path>,
) -> bool {
    let bare = bare_plugin_name(name);
    if bare.is_empty() {
        return false;
    }
    if bare == REMOTE_PLUGIN_NAME {
        return is_remote_extension_ready(agent);
    }
    let (enabled, disabled) = collect_config_plugin_sets(agent);
    if !enabled.contains(&bare) || disabled.contains(&bare) {
        return false;
    }
    plugins_root
        .and_then(|root| PluginManager::load(root.to_path_buf()).ok())
        .is_some_and(|mgr| {
            mgr.list_installed()
                .into_iter()
                .any(|(id, _)| id.name() == bare)
        })
}

/// 枚举当前已安装且处于启用状态的外部插件裸名集合（用于桌面 UI 缓存与按需显隐）。
pub fn list_active_plugin_names(agent: &MinimalAgent) -> BTreeSet<String> {
    let root = zhuye_plugin::default_plugins_root();
    list_active_plugin_names_with_root(agent, root.as_deref())
}

/// 判断指定外部插件或桌面扩展是否已安装并启用（`remote-connect` 同时检查 Sidecar 就绪态）。
pub fn is_plugin_active(agent: &MinimalAgent, name: &str) -> bool {
    let root = zhuye_plugin::default_plugins_root();
    is_plugin_active_with_root(agent, name, root.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_plugin::{MarketplaceName, PluginScope};

    fn install_dummy_plugin(plugins_root: &Path, name: &str) {
        let src = plugins_root.parent().unwrap().join(format!("src-{name}"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("plugin.toml"),
            format!("name = \"{name}\"\nversion = \"0.1.0\"\n"),
        )
        .unwrap();
        let mut mgr = PluginManager::load(plugins_root.to_path_buf()).unwrap();
        let mkt = MarketplaceName::inline();
        mgr.install_local(src, &mkt, PluginScope::User).unwrap();
        mgr.save().unwrap();
    }

    #[test]
    fn requires_both_installed_and_enabled_for_external_plugins() {
        let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
        let agent = MinimalAgent::new_empty_isolated();
        let tmp = tempfile::tempdir().unwrap();
        let plugins_root = tmp.path().join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();

        // 1. 仅写入 enabled_plugins 但磁盘未安装插件 → 仍为 false（防空露出 UI）
        {
            let mut cfg = agent.inner.cfg.write();
            cfg.plugins.enabled_plugins.push("kms@inline".to_string());
        }
        assert!(!is_plugin_active_with_root(
            &agent,
            "kms",
            Some(&plugins_root)
        ));
        assert!(!list_active_plugin_names_with_root(&agent, Some(&plugins_root)).contains("kms"));

        // 2. 磁盘已安装且 config 已启用 → 变为 true
        install_dummy_plugin(&plugins_root, "kms");
        assert!(is_plugin_active_with_root(
            &agent,
            "kms@inline",
            Some(&plugins_root)
        ));
        assert!(list_active_plugin_names_with_root(&agent, Some(&plugins_root)).contains("kms"));

        // 3. 加入 disabled_plugins → 立刻隐藏
        {
            let mut cfg = agent.inner.cfg.write();
            cfg.plugins.disabled_plugins.push("kms@inline".to_string());
        }
        assert!(!is_plugin_active_with_root(
            &agent,
            "kms",
            Some(&plugins_root)
        ));
        assert!(!list_active_plugin_names_with_root(&agent, Some(&plugins_root)).contains("kms"));
    }

    #[test]
    fn remote_connect_tracks_remote_extension_ready_gate() {
        let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
        let agent = MinimalAgent::new_empty_isolated();
        let tmp = tempfile::tempdir().unwrap();
        let plugins_root = tmp.path().join("plugins");
        std::fs::create_dir_all(&plugins_root).unwrap();

        assert!(!is_plugin_active_with_root(
            &agent,
            REMOTE_PLUGIN_NAME,
            Some(&plugins_root)
        ));
        crate::remote_ext::stage_dev_extension_for_test(&agent);
        assert!(is_plugin_active_with_root(
            &agent,
            REMOTE_PLUGIN_NAME,
            Some(&plugins_root)
        ));
        assert!(
            list_active_plugin_names_with_root(&agent, Some(&plugins_root))
                .contains(REMOTE_PLUGIN_NAME)
        );
    }
}
