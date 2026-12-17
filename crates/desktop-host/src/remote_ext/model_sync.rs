//! 本地模型组（`[[model_group]]`、`[active]`、`[context_windows]`、`[routing]`、`[model_discovery]`）
//! 与 `secret://` 加密凭据的脱敏合并及同期载荷构造（服务 `HostReverseReq::PrepareModelSync`）。

use std::collections::BTreeSet;

use zhuye_config::ZhuyeConfig;
use zhuye_secrets::{SecretStore, parse_secret_uri};

use crate::state::MinimalAgent;

fn validate_secret_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '-'))
    {
        return Err(format!("非法的 secret 引用键名: {name:?}"));
    }
    Ok(trimmed)
}

/// 收集本地全部模型组引用到的 `secret://<key>` 键名（去重保序）。
pub fn collect_referenced_secret_names(cfg: &ZhuyeConfig) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for g in &cfg.model_group {
        if let Some(ref ak) = g.api_key
            && let Some(k) = parse_secret_uri(ak)
        {
            keys.insert(k.to_string());
        }
        for c in &g.credentials {
            if let Some(k) = parse_secret_uri(&c.api_key) {
                keys.insert(k.to_string());
            }
        }
    }
    keys.into_iter().collect()
}

/// 提取模型配置树并保留远端非模型配置段落。
pub fn build_synced_config_toml(
    local_cfg: &ZhuyeConfig,
    remote_existing_toml: &str,
) -> Result<String, String> {
    let mut remote_table: toml::Table = if remote_existing_toml.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(remote_existing_toml)
            .map_err(|e| format!("解析远端 config.toml 失败（已中止覆写以保护原配置）: {e}"))?
    };

    let local_table =
        toml::Table::try_from(local_cfg).map_err(|e| format!("序列化本地配置失败: {e}"))?;

    if let Some(toml::Value::Table(local_active)) = local_table.get("active") {
        let mut active_tbl = match remote_table.remove("active") {
            Some(toml::Value::Table(existing)) => existing,
            _ => toml::Table::new(),
        };
        for key in ["group", "credential"] {
            if let Some(val) = local_active.get(key) {
                active_tbl.insert(key.to_string(), val.clone());
            } else {
                active_tbl.remove(key);
            }
        }
        if !active_tbl.is_empty() {
            remote_table.insert("active".to_string(), toml::Value::Table(active_tbl));
        }
    }

    if let Some(groups) = local_table.get("model_group") {
        remote_table.insert("model_group".to_string(), groups.clone());
    }
    for key in ["context_windows", "routing", "model_discovery", "model"] {
        if let Some(val) = local_table.get(key) {
            remote_table.insert(key.to_string(), val.clone());
        } else {
            remote_table.remove(key);
        }
    }

    toml::to_string_pretty(&remote_table).map_err(|e| format!("生成同步 config.toml 失败: {e}"))
}

/// 准备模型同步载荷（两阶段：`remote_existing_toml = None` 返回待推密钥；`Some(...)` 返回合并后 TOML）。
pub fn prepare_model_sync_payload(
    agent: &MinimalAgent,
    remote_existing_toml: Option<&str>,
) -> Result<serde_json::Value, String> {
    let local_cfg = agent.inner.cfg.read().clone();
    if local_cfg.model_group.is_empty() && local_cfg.active.group.is_none() {
        return Ok(serde_json::json!({ "needed": false }));
    }

    if let Some(remote_raw) = remote_existing_toml {
        let merged_toml = build_synced_config_toml(&local_cfg, remote_raw)?;
        return Ok(serde_json::json!({
            "needed": true,
            "merged_toml": merged_toml,
            "group_count": local_cfg.model_group.len(),
            "active_group": local_cfg.active.group,
        }));
    }

    let secret_names = collect_referenced_secret_names(&local_cfg);
    let mut secrets: Vec<(String, String)> = Vec::new();
    if !secret_names.is_empty() {
        let store = SecretStore::open(zhuye_config::default_secrets_dir())
            .map_err(|e| format!("打开本地密钥库失败: {e}"))?;
        for name in &secret_names {
            let safe_name = validate_secret_name(name)?;
            if let Some(val) = store
                .get(safe_name)
                .map_err(|e| format!("读取本地密钥 `{safe_name}` 失败: {e}"))?
            {
                secrets.push((safe_name.to_string(), val));
            }
        }
    }
    Ok(serde_json::json!({
        "needed": true,
        "secrets": secrets,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_config::schema::ModelGroupSection;

    #[test]
    fn build_synced_toml_preserves_remote_non_model_sections() {
        let mut cfg = ZhuyeConfig::default();
        cfg.active.group = Some("g1".into());
        cfg.model_group.push(ModelGroupSection {
            id: "g1".into(),
            ..Default::default()
        });
        let remote = "[sandbox]\nos_level = \"off\"\n";
        let merged = build_synced_config_toml(&cfg, remote).expect("merge toml");
        assert!(merged.contains("[sandbox]"));
        assert!(merged.contains("[[model_group]]"));
        assert!(merged.contains("group = \"g1\""));
    }
}
