//! 内置门控插件目录、磁盘插件 `user_config` 架构映射与 `[plugins.config.<name>]` 保存服务。

use serde::{Deserialize, Serialize};
pub use zhuye_model_routing::{ModelRoutingConfig, TierBindingsConfig};
use zhuye_plugin::manifest::{PluginManifest, UserConfigType};
pub use zhuye_plugin::{
    bundled_plugin_default_on, bundled_plugin_enabled, bundled_plugin_enabled_with_profile,
};
pub use zhuye_protocol::{Op, PluginProfile, PluginsConfiguredEvent};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

use super::bundled_catalog::{
    bundled_description, bundled_user_config_fields, lookup_plugin_config_value,
    validate_bundled_plugin_config,
};
use super::load_plugin_manager;

/// 插件 `user_config` 单个配置字段描述与当前值（供原生 UI 自动生成表单）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PluginUserConfigField {
    pub key: String,
    pub field_type: String,
    pub title: String,
    pub description: Option<String>,
    pub required: bool,
    pub sensitive: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub default_value: Option<serde_json::Value>,
    pub value: serde_json::Value,
}

/// 内置门控 / 运行时插件展示条目（对应上游 `BUNDLED_PLUGIN_DEFAULTS`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BundledPluginInfo {
    pub name: String,
    pub enabled: bool,
    pub default_enabled: bool,
    pub runtime_mounted: bool,
    /// 已启用（`enabled == true`）但尚未激活运行（`runtime_mounted == false`）时的原因代码
    ///（`"needs_quota"` | `"needs_api_key"` | `"awaiting_session"` | `"standby"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive_reason: Option<String>,
    pub description: String,
    pub user_config: Vec<PluginUserConfigField>,
    pub current_config: serde_json::Value,
}

/// 已安装磁盘插件声明了 `[user_config]` 时的表单信息。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiskPluginConfigEntry {
    pub plugin_id: String,
    pub fields: Vec<PluginUserConfigField>,
    pub current_config: serde_json::Value,
}

fn manifest_fields(
    manifest: &PluginManifest,
    resolved: &serde_json::Value,
) -> Vec<PluginUserConfigField> {
    let obj = resolved.as_object();
    manifest
        .user_config
        .iter()
        .map(|(key, opt)| {
            let field_type = match opt.r#type {
                UserConfigType::String => "string",
                UserConfigType::Number => "number",
                UserConfigType::Boolean => "boolean",
                UserConfigType::Directory => "directory",
                UserConfigType::File => "file",
            };
            let val = obj
                .and_then(|m| m.get(key))
                .cloned()
                .or_else(|| opt.default.clone())
                .unwrap_or(serde_json::Value::Null);
            PluginUserConfigField {
                key: key.clone(),
                field_type: field_type.to_string(),
                title: opt.title.clone(),
                description: (!opt.description.trim().is_empty()).then(|| opt.description.clone()),
                required: opt.required,
                sensitive: opt.sensitive,
                min: opt.min,
                max: opt.max,
                default_value: opt.default.clone(),
                value: val,
            }
        })
        .collect()
}

/// 列出全部内置门控与运行时插件的状态与配置字段。
pub async fn list_bundled_plugins(agent: &MinimalAgent) -> Vec<BundledPluginInfo> {
    let cfg = agent.inner.cfg.read().clone();
    let runtime = agent.plugin_runtime();
    let mounted_names: std::collections::HashSet<String> = {
        let guard = runtime.lock().await;
        if let Some(rt) = guard.as_ref() {
            zhuye_plugin::BUNDLED_PLUGIN_DEFAULTS
                .iter()
                .filter(|(name, _)| rt.is_runtime_mounted(name))
                .map(|(name, _)| (*name).to_string())
                .collect()
        } else {
            std::collections::HashSet::new()
        }
    };
    let smart_switch_active = agent.inner.smart_switch.lock().is_some();

    zhuye_plugin::BUNDLED_PLUGIN_DEFAULTS
        .iter()
        .map(|(name, default_on)| {
            let enabled = zhuye_plugin::bundled_plugin_enabled_with_profile(
                name,
                cfg.plugins.profile,
                &cfg.plugins.enabled_plugins,
                &cfg.plugins.disabled_plugins,
            );
            let raw = lookup_plugin_config_value(&cfg.plugins.config, name);
            let user_config = bundled_user_config_fields(name, raw.as_ref());
            let runtime_mounted = match *name {
                "smart-switch" => enabled && smart_switch_active,
                "model-routing" | "background-watch" | "privacy-masking" | "deliverables"
                | "btw" | "arena" | "spill-locator" | "memory-curator" | "skill-curator"
                | "turn-meter" | "harness-profile" | "code-mode" | "workflow-dag" | "plan-mode"
                | "goal-mode" | "smart-prompt" => mounted_names.contains(*name),
                "tool-defer" => enabled && agent.tools().get("deferred_call").is_some(),
                "web-search" => enabled && agent.tools().get("web_search").is_some(),
                "notebook" => enabled && agent.tools().get("notebook_edit").is_some(),
                "lsp" => enabled && agent.tools().get("lsp").is_some(),
                _ => enabled,
            };
            let inactive_reason = if enabled && !runtime_mounted {
                Some(
                    match *name {
                        "smart-switch" => "needs_quota",
                        "web-search" => "needs_api_key",
                        "lsp" | "tool-defer" | "notebook" => "standby",
                        _ if agent.bound_session_id().is_none() => "awaiting_session",
                        _ => "standby",
                    }
                    .to_string(),
                )
            } else {
                None
            };
            BundledPluginInfo {
                name: (*name).to_string(),
                enabled,
                default_enabled: *default_on,
                runtime_mounted,
                inactive_reason,
                description: bundled_description(name).to_string(),
                user_config,
                current_config: raw
                    .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new())),
            }
        })
        .collect()
}

/// 列出声明了 `user_config` 的已安装磁盘插件架构与当前值。
pub fn list_disk_plugin_configs(agent: &MinimalAgent) -> HostResult<Vec<DiskPluginConfigEntry>> {
    let cfg = agent.inner.cfg.read().clone();
    let manager = load_plugin_manager()?;
    let mut out = Vec::new();
    for (id, entry) in manager.list_installed() {
        let Some(manifest_path) = PluginManifest::find_in_dir(&entry.install_path) else {
            continue;
        };
        let Ok(manifest) = PluginManifest::from_path(&manifest_path) else {
            continue;
        };
        if manifest.user_config.is_empty() {
            continue;
        }
        let raw = lookup_plugin_config_value(&cfg.plugins.config, id.as_str());
        let resolved = zhuye_plugin::resolve_plugin_config(&manifest, raw.as_ref())
            .unwrap_or_else(|_| raw.unwrap_or_else(|| serde_json::json!({})));
        out.push(DiskPluginConfigEntry {
            plugin_id: id.as_str().to_string(),
            fields: manifest_fields(&manifest, &resolved),
            current_config: resolved,
        });
    }
    Ok(out)
}

/// 校验并持久化 `[plugins.config.<plugin_id>]`，同时触发 Plugin v2 热重载。
pub async fn save_plugin_config(
    agent: &MinimalAgent,
    id: String,
    values: serde_json::Value,
) -> HostResult<()> {
    let key = id.trim().to_string();
    if key.is_empty() {
        return Err(HostError {
            msg: "plugin id cannot be empty".into(),
        });
    }
    let mut normalized_values = validate_plugin_config(&key, values)?;
    // 若该插件的 desktop.toml 声明了 secret_config_fields，敏感值转入加密 SecretStore，禁止明文落盘 config.toml。
    let bare = key.split('@').next().unwrap_or(&key);
    if let Some(loaded) = agent.inner.desktop_plugins.find_plugin(bare)
        && !loaded.manifest.secret_config_fields.is_empty()
        && let Some(obj) = normalized_values.as_object_mut()
    {
        for field in &loaded.manifest.secret_config_fields {
            if let Some(val) = obj.remove(field)
                && let Some(secret_str) = val.as_str()
                && !secret_str.trim().is_empty()
                && secret_str != "***"
            {
                let _ = crate::desktop_plugins::permissions::write_plugin_secret(
                    bare,
                    field,
                    secret_str,
                );
            }
        }
    }
    let sync_remote_values = (bare == crate::remote_ext::REMOTE_PLUGIN_NAME)
        .then(|| normalized_values.clone());
    crate::state::config_tx::mutate_config(
        agent,
        crate::state::config_tx::ReloadMode::Strict,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |new_cfg| {
            // 兼容 `<name>@<mkt>` 与裸名双键写法：清理旧裸名并写规范键。
            let bare = key.split('@').next().unwrap_or(&key);
            if bare != key {
                new_cfg.plugins.config.remove(bare);
            }
            new_cfg.plugins.config.insert(key, normalized_values);
            Ok(())
        },
    )
    .await?;
    if let Some(val) = sync_remote_values {
        super::remote_connect::sync_remote_config_from_plugin_values(agent, &val);
        let _ = crate::remote_ext::sync_extension_state(agent).await;
    }
    Ok(())
}

fn validate_plugin_config(key: &str, values: serde_json::Value) -> HostResult<serde_json::Value> {
    if !values.is_object() {
        return Err(HostError {
            msg: "plugin config must be a JSON object".into(),
        });
    }
    let bare = key.split('@').next().unwrap_or(key);
    if let Some(res) = validate_bundled_plugin_config(bare, &values) {
        return res;
    }
    let checked = if bare == crate::remote_ext::REMOTE_PLUGIN_NAME {
        super::remote_connect::validate_remote_connect_user_config(&values)?
    } else {
        values
    };
    if let Ok(manager) = load_plugin_manager()
        && let Ok(pid) = zhuye_plugin::PluginId::parse_user_input(key)
        && let Some(entry) = manager.lookup_entry(&pid)
        && let Some(manifest_path) = PluginManifest::find_in_dir(&entry.install_path)
        && let Ok(manifest) = PluginManifest::from_path(&manifest_path)
    {
        return zhuye_plugin::resolve_plugin_config(&manifest, Some(&checked)).map_err(|e| {
            HostError {
                msg: format!("invalid user_config for {key}: {e}"),
            }
        });
    }
    Ok(checked)
}

/// 读取当前配置声明的插件装配预设档位（`Standard` / `Pure`）。
pub fn get_plugin_profile(agent: &MinimalAgent) -> PluginProfile {
    agent.read_cfg(|cfg| cfg.plugins.profile)
}

/// 更新 `[plugins].profile` 预设档位并触发实时配置事务重载。
pub async fn set_plugin_profile(agent: &MinimalAgent, profile: PluginProfile) -> HostResult<()> {
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::Strict,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.plugins.profile == profile {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            cfg.plugins.profile = profile;
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    Ok(())
}

/// 获取当前插件能力快照（优先读绑定线程的实时挂载结果，否则按配置计算基准快照）。
pub fn plugin_capabilities_snapshot(agent: &MinimalAgent) -> PluginsConfiguredEvent {
    if agent.bound_session_id().is_some()
        && let Some(thread) = agent.current_thread()
    {
        let cap = thread.plugin_capabilities();
        if !cap.bundled_plugins.is_empty() {
            return cap;
        }
    }
    agent.read_cfg(|cfg| {
        zhuye_plugin::compute_plugin_capabilities_snapshot(
            cfg.plugins.profile,
            &cfg.plugins.enabled_plugins,
            &cfg.plugins.disabled_plugins,
            std::iter::empty(),
        )
    })
}

/// 向当前会话提交 `Op::QueryPlugins` 请求即时广播 `EventMsg::PluginState`。
pub async fn query_plugins(agent: &MinimalAgent) -> HostResult<String> {
    agent
        .submit_op(Op::QueryPlugins)
        .await
        .map_err(HostError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_all_bundled_plugins_and_validates_model_routing_config() {
        let agent = MinimalAgent::new_empty_isolated();
        let bundled = list_bundled_plugins(&agent).await;
        assert_eq!(bundled.len(), zhuye_plugin::BUNDLED_PLUGIN_DEFAULTS.len());
        let mr = bundled
            .iter()
            .find(|b| b.name == "model-routing")
            .expect("model-routing bundled entry");
        assert!(mr.enabled);
        assert!(mr.default_enabled);
        assert_eq!(mr.inactive_reason.as_deref(), Some("awaiting_session"));
        assert!(mr.user_config.iter().any(|f| f.key == "auto_tier"));

        let sw = bundled
            .iter()
            .find(|b| b.name == "smart-switch")
            .expect("smart-switch bundled entry");
        assert!(sw.enabled);
        assert!(!sw.runtime_mounted);
        assert_eq!(sw.inactive_reason.as_deref(), Some("needs_quota"));

        let td = bundled
            .iter()
            .find(|b| b.name == "tool-defer")
            .expect("tool-defer bundled entry");
        assert!(!td.enabled);
        assert!(td.inactive_reason.is_none());

        assert!(
            validate_plugin_config("model-routing", serde_json::json!({"hysteresis": 0})).is_err()
        );
        assert!(
            validate_plugin_config(
                "model-routing",
                serde_json::json!({"auto_tier": false, "hysteresis": 4})
            )
            .is_ok()
        );

        let bw = bundled
            .iter()
            .find(|b| b.name == "background-watch")
            .expect("background-watch bundled entry");
        assert!(bw.enabled);
        assert!(bw.default_enabled);
        assert!(
            bw.user_config
                .iter()
                .any(|f| f.key == "auto_wake_on_finish")
        );
        assert!(
            validate_plugin_config(
                "background-watch",
                serde_json::json!({"default_wait_timeout_ms": 100})
            )
            .is_err()
        );
        assert!(
            validate_plugin_config(
                "background-watch",
                serde_json::json!({"auto_wake_on_finish": false, "default_wait_timeout_ms": 30000})
            )
            .is_ok()
        );
    }

    #[tokio::test]
    async fn bundled_validates_default_plugins_and_schema() {
        let agent = MinimalAgent::new_empty_isolated();
        let bundled = list_bundled_plugins(&agent).await;
        assert_eq!(bundled.len(), 24, "应包含 24 个默认内置插件");
        for name in [
            "plan-mode",
            "goal-mode",
            "smart-prompt",
            "privacy-masking",
            "deliverables",
            "turn-meter",
            "harness-profile",
            "btw",
            "arena",
            "spill-locator",
            "memory-curator",
            "notes-recall",
            "skill-curator",
            "code-mode",
            "workflow-dag",
        ] {
            assert!(
                bundled.iter().any(|b| b.name == name),
                "应暴露 {name} 内置插件条目"
            );
        }

        set_plugin_profile(&agent, PluginProfile::Pure)
            .await
            .expect("切换 Pure 预设应成功");
        assert_eq!(get_plugin_profile(&agent), PluginProfile::Pure);
        let caps = plugin_capabilities_snapshot(&agent);
        assert_eq!(caps.profile, "pure");
        assert!(
            caps.bundled_plugins.iter().all(|b| !b.enabled),
            "Pure 预设且无显式白名单时应关闭全部默认内置插件"
        );
        set_plugin_profile(&agent, PluginProfile::Standard)
            .await
            .expect("切回 Standard 预设应成功");

        assert!(
            validate_plugin_config("harness-profile", serde_json::json!({"profile": "strict"}))
                .is_ok()
        );
        assert!(
            validate_plugin_config("harness-profile", serde_json::json!({"profile": "bogus"}))
                .is_err()
        );
        assert!(
            validate_plugin_config("turn-meter", serde_json::json!({"warn_ratio": 0.9})).is_ok()
        );
        assert!(
            validate_plugin_config("turn-meter", serde_json::json!({"warn_ratio": 2.0})).is_err()
        );
        assert!(
            validate_plugin_config(
                "privacy-masking",
                serde_json::json!({"mask_secrets": false})
            )
            .is_ok()
        );
    }
}
