//! 内置门控插件目录、磁盘插件 `user_config` 架构映射与 `[plugins.config.<name>]` 保存服务。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
pub use zhuye_model_routing::{ModelRoutingConfig, TierBindingsConfig};
use zhuye_plugin::manifest::{PluginManifest, UserConfigType};
pub use zhuye_plugin::{bundled_plugin_default_on, bundled_plugin_enabled};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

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

fn bundled_description(name: &str) -> &'static str {
    match name {
        "web-search" => "注册 web_search 联网检索工具（需配置 Brave API Key）",
        "notebook" => "注册 notebook_edit Jupyter Notebook 编辑工具",
        "verify-hooks" => "开启 verification / test_runner 回合停机自校验钩子",
        "lsp" => "启用语言服务器协议工具 lsp（按工作区按需启动）",
        "goal-queue" => "启用 Goal 长程自校验与队列调度语义",
        "tool-defer" => "启用 deferred_call 与 MCP 工具目录延迟加载，显著压缩工具 Schema Token",
        "model-routing" => "启用 TierRouter 自动分级、effort 复杂度路由、跨模型降级与配额冷却钩子",
        "smart-switch" => "启用编码套餐/钱包余额后台轮询、提前冷却与整组耗尽自动切组信号",
        _ => "内置门控插件",
    }
}

fn lookup_plugin_config_value(
    configs: &HashMap<String, serde_json::Value>,
    id: &str,
) -> Option<serde_json::Value> {
    let bare = id.split('@').next().unwrap_or(id);
    configs.get(id).or_else(|| configs.get(bare)).cloned()
}

fn model_routing_fields(raw: Option<&serde_json::Value>) -> Vec<PluginUserConfigField> {
    let obj = raw.and_then(|v| v.as_object());
    let bool_val = |key: &str, default: bool| {
        obj.and_then(|m| m.get(key))
            .cloned()
            .unwrap_or_else(|| serde_json::Value::Bool(default))
    };
    let hysteresis_val = obj
        .and_then(|m| m.get("hysteresis"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!(2));

    vec![
        PluginUserConfigField {
            key: "auto_tier".into(),
            field_type: "boolean".into(),
            title: "启发式自动分级 (auto_tier)".into(),
            description: Some("按上下文规模与提示特征在 cheap / standard / flagship 间切换".into()),
            required: false,
            sensitive: false,
            min: None,
            max: None,
            default_value: Some(serde_json::Value::Bool(true)),
            value: bool_val("auto_tier", true),
        },
        PluginUserConfigField {
            key: "hysteresis".into(),
            field_type: "number".into(),
            title: "降档迟滞轮数 (hysteresis)".into(),
            description: Some("连续多少轮低复杂度任务才从高档退回低档以保护 prompt cache".into()),
            required: false,
            sensitive: false,
            min: Some(1.0),
            max: Some(20.0),
            default_value: Some(serde_json::json!(2)),
            value: hysteresis_val,
        },
        PluginUserConfigField {
            key: "quota_tracking".into(),
            field_type: "boolean".into(),
            title: "配额统计与耗尽冷却 (quota_tracking)".into(),
            description: Some("在 AfterModelCall 统计用量并在触达阈值时触发凭据冷却".into()),
            required: false,
            sensitive: false,
            min: None,
            max: None,
            default_value: Some(serde_json::Value::Bool(true)),
            value: bool_val("quota_tracking", true),
        },
        PluginUserConfigField {
            key: "models_dev_refresh".into(),
            field_type: "boolean".into(),
            title: "models.dev 后台刷新 (models_dev_refresh)".into(),
            description: Some("按 24h TTL 异步刷新模型目录元数据（mock 模式自动跳过）".into()),
            required: false,
            sensitive: false,
            min: None,
            max: None,
            default_value: Some(serde_json::Value::Bool(true)),
            value: bool_val("models_dev_refresh", true),
        },
    ]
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
            let enabled = zhuye_plugin::bundled_plugin_enabled(
                name,
                &cfg.plugins.enabled_plugins,
                &cfg.plugins.disabled_plugins,
            );
            let raw = lookup_plugin_config_value(&cfg.plugins.config, name);
            let user_config = if *name == "model-routing" {
                model_routing_fields(raw.as_ref())
            } else {
                Vec::new()
            };
            let runtime_mounted = match *name {
                "smart-switch" => enabled && smart_switch_active,
                "model-routing" => mounted_names.contains(*name),
                "tool-defer" => enabled && agent.tools().get("deferred_call").is_some(),
                "web-search" => enabled && agent.tools().get("web_search").is_some(),
                "notebook" => enabled && agent.tools().get("notebook_edit").is_some(),
                "lsp" => enabled && agent.tools().get("lsp").is_some(),
                _ => enabled,
            };
            BundledPluginInfo {
                name: (*name).to_string(),
                enabled,
                default_enabled: *default_on,
                runtime_mounted,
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
    let normalized_values = validate_plugin_config(&key, values)?;
    let _config_write = agent.inner.config_write_lock.lock().await;
    let mut new_cfg = agent.inner.cfg.read().clone();
    // 兼容 `<name>@<mkt>` 与裸名双键写法：清理旧裸名并写规范键。
    let bare = key.split('@').next().unwrap_or(&key);
    if bare != key {
        new_cfg.plugins.config.remove(bare);
    }
    new_cfg.plugins.config.insert(key, normalized_values);
    let old_cfg = super::super::config::persist_config(agent, new_cfg.clone())?;
    if let Some(err) =
        crate::state::reload::hot_reload_provider_stack(agent, &old_cfg, &new_cfg).await
    {
        return Err(HostError {
            msg: format!("plugin config saved, but runtime reload failed: {err}"),
        });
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
    if bare == "model-routing" {
        let parsed: zhuye_model_routing::ModelRoutingConfig =
            serde_json::from_value(values.clone()).map_err(|e| HostError {
                msg: format!("invalid model-routing config: {e}"),
            })?;
        if parsed.hysteresis == 0 || parsed.hysteresis > 20 {
            return Err(HostError {
                msg: "model-routing.hysteresis must be between 1 and 20".into(),
            });
        }
        return Ok(values);
    }
    if let Ok(manager) = load_plugin_manager()
        && let Ok(pid) = zhuye_plugin::PluginId::parse_user_input(key)
        && let Some(entry) = manager.lookup_entry(&pid)
        && let Some(manifest_path) = PluginManifest::find_in_dir(&entry.install_path)
        && let Ok(manifest) = PluginManifest::from_path(&manifest_path)
    {
        return zhuye_plugin::resolve_plugin_config(&manifest, Some(&values)).map_err(|e| {
            HostError {
                msg: format!("invalid user_config for {key}: {e}"),
            }
        });
    }
    Ok(values)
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
        assert!(mr.user_config.iter().any(|f| f.key == "auto_tier"));

        let td = bundled
            .iter()
            .find(|b| b.name == "tool-defer")
            .expect("tool-defer bundled entry");
        assert!(!td.enabled);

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
    }
}
