//! 授权成功后的密库写入、`[[model_group.credentials]]` 迁移/Upsert 与凭据管理。

use std::collections::BTreeMap;

use zhuye_config::{CredentialConfig, ModelGroupSection, QuotaConfig, ZhuyeConfig};
use zhuye_secrets::{OAuthSecretPayload, SecretStore, parse_secret_uri};

use crate::error::{HostError, HostResult};
use crate::services::config;
use crate::services::models::ModelProvidersUiCatalog;
use crate::services::models::editor::add_provider_from_preset;
use crate::state::MinimalAgent;

/// 授权完成后等待落盘的一条凭据描述。
#[derive(Debug, Clone)]
pub struct AuthorizedCredentialWrite {
    pub label: String,
    /// `api_key` 原文（如智谱 / OpenRouter）或 `secret://<key>` 引用串（OAuth Token）。
    pub api_key: String,
    pub base_url: Option<String>,
    /// 若需要同步修正组协议（例如 `"openai"` / `"anthropic"`）。
    pub endpoint: Option<&'static str>,
    pub responses_api: Option<bool>,
    pub model: Option<String>,
    pub auth_mode: Option<String>,
    pub quota: Option<QuotaConfig>,
    pub extra_headers: BTreeMap<String, String>,
    /// 需同步写入 `SecretStore` 的 OAuth 负载（`(entry_key, payload)`）。
    pub oauth_secret: Option<(String, OAuthSecretPayload)>,
    /// 当组级 `base_url` 应随之调整时（如首次绑定智谱 Coding Plan）覆盖或填充组默认地址。
    pub group_base_url_override: Option<String>,
}

/// 将单条授权凭据安全写入 `SecretStore`（若有 OAuth 负载），并提交更新 `config.toml` + 侧车目录。
pub async fn commit_authorized_credentials(
    agent: &MinimalAgent,
    group_id: &str,
    preset_id: Option<&str>,
    writes: &[AuthorizedCredentialWrite],
    zh_cn: bool,
) -> HostResult<Vec<String>> {
    if writes.is_empty() {
        return Err(HostError {
            msg: "未选择任何要导入的账号凭据".into(),
        });
    }

    let store = SecretStore::open(zhuye_config::default_secrets_dir()).map_err(|e| HostError {
        msg: format!("打开安全密钥库失败: {e}"),
    })?;
    for w in writes {
        if let Some((ref key, ref payload)) = w.oauth_secret {
            store.set_oauth(key, payload).map_err(|e| HostError {
                msg: format!("加密保存 OAuth 凭据失败: {e}"),
            })?;
        }
    }

    let (final_labels, obsolete_secrets, committed_cfg) =
        crate::state::config_tx::mutate_config_and_catalog(
            agent,
            crate::state::config_tx::ReloadMode::BestEffort,
            |cfg, catalog| {
                let mut obsolete_secrets = Vec::new();
                let mut final_labels = Vec::with_capacity(writes.len());
                let mut effective_group_id = group_id.trim().to_string();

                for (idx, w) in writes.iter().enumerate() {
                    let (gid, label, replaced_secret) = apply_authorized_credential_to_config(
                        cfg,
                        catalog,
                        &effective_group_id,
                        if idx == 0 { preset_id } else { None },
                        w,
                        zh_cn,
                    )?;
                    effective_group_id = gid;
                    final_labels.push(label);
                    if let Some(old_ref) = replaced_secret {
                        obsolete_secrets.push(old_ref);
                    }
                }
                Ok((final_labels, obsolete_secrets, cfg.clone()))
            },
        )
        .await?;

    // 删除不再被任何凭据引用的旧密库条目。
    for old_ref in obsolete_secrets {
        if !secret_ref_still_in_use(&committed_cfg, &old_ref) {
            let _ = store.delete_secret_ref(&old_ref);
        }
    }
    Ok(final_labels)
}

/// 纯内存函数：在 `ZhuyeConfig` / `ModelProvidersUiCatalog` 中创建或更新模型组并 Upsert 授权凭据。
///
/// 若模型组原先只有单值 `group.api_key` 而 `credentials` 为空，自动将其迁移为
/// `label = "default"` 的首条凭据，避免 `credentials` 非空后单值 key 被静默忽略。
pub fn apply_authorized_credential_to_config(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    preset_id: Option<&str>,
    write: &AuthorizedCredentialWrite,
    zh_cn: bool,
) -> HostResult<(String, String, Option<String>)> {
    let target_gid = ensure_target_group_exists(cfg, catalog, group_id, preset_id, write, zh_cn);
    let group = cfg
        .model_group
        .iter_mut()
        .find(|g| g.id.trim() == target_gid)
        .ok_or_else(|| HostError {
            msg: format!("未找到目标模型组 '{target_gid}'"),
        })?;

    // 迁移存量单值 api_key，保护已有手填 key 不因开启多账号凭据池而丢失。
    if group.credentials.is_empty()
        && let Some(legacy_key) = group.api_key.take().filter(|k| !k.trim().is_empty())
    {
        group.credentials.push(CredentialConfig {
            label: "default".into(),
            api_key: legacy_key,
            base_url: group.base_url.clone(),
            model: group.model.clone(),
            weight: 1,
            ..Default::default()
        });
    } else {
        group.api_key = None;
    }

    if let Some(ep) = write.endpoint {
        group.endpoint = ep.to_string();
    }
    if let Some(resp_api) = write.responses_api {
        group.responses_api = resp_api;
    }
    if let Some(ref base) = write.group_base_url_override {
        group.base_url = Some(base.clone());
    } else if group
        .base_url
        .as_deref()
        .is_none_or(|b| b.trim().is_empty())
        && let Some(ref cred_base) = write.base_url
    {
        group.base_url = Some(cred_base.clone());
    }
    if group.model.as_deref().is_none_or(|m| m.trim().is_empty())
        && let Some(ref model) = write.model
    {
        group.model = Some(model.clone());
    }

    let label = write.label.trim().to_string();
    let new_entry = CredentialConfig {
        label: label.clone(),
        api_key: write.api_key.clone(),
        base_url: write.base_url.clone(),
        model: write.model.clone(),
        weight: 1,
        cooldown_override_secs: None,
        quota: write.quota.clone(),
        auth_mode: write.auth_mode.clone(),
        extra_headers: write.extra_headers.clone(),
    };

    let mut replaced_secret = None;
    if let Some(existing) = group
        .credentials
        .iter_mut()
        .find(|c| c.label.eq_ignore_ascii_case(&label))
    {
        if existing.api_key != new_entry.api_key && parse_secret_uri(&existing.api_key).is_some() {
            replaced_secret = Some(existing.api_key.clone());
        }
        *existing = new_entry;
    } else {
        group.credentials.push(new_entry);
    }

    if cfg.active.group.is_none() {
        cfg.active.group = Some(target_gid.clone());
    }
    if cfg.active.group.as_deref() == Some(target_gid.as_str()) && cfg.active.credential.is_none() {
        cfg.active.credential = Some(label.clone());
    }

    catalog.reconcile_with_config(cfg);
    if let Some(meta) = catalog.providers.get_mut(&target_gid) {
        meta.enabled = true;
    }

    Ok((target_gid, label, replaced_secret))
}

fn ensure_target_group_exists(
    cfg: &mut ZhuyeConfig,
    catalog: &mut ModelProvidersUiCatalog,
    group_id: &str,
    preset_id: Option<&str>,
    write: &AuthorizedCredentialWrite,
    zh_cn: bool,
) -> String {
    let trimmed = group_id.trim();
    if !trimmed.is_empty() && cfg.model_group.iter().any(|g| g.id.trim() == trimmed) {
        return trimmed.to_string();
    }
    if let Some(pid) = preset_id
        && let Some(created) = add_provider_from_preset(cfg, catalog, pid, zh_cn)
    {
        return created.id;
    }
    let fallback_id = if trimmed.is_empty() {
        "custom-oauth".to_string()
    } else {
        trimmed.to_string()
    };
    cfg.model_group.push(ModelGroupSection {
        id: fallback_id.clone(),
        endpoint: write.endpoint.unwrap_or("openai").to_string(),
        base_url: write.base_url.clone(),
        model: write.model.clone(),
        responses_api: write.responses_api.unwrap_or(false),
        ..Default::default()
    });
    fallback_id
}

fn secret_ref_still_in_use(cfg: &ZhuyeConfig, ref_uri: &str) -> bool {
    cfg.model_group.iter().any(|g| {
        g.api_key.as_deref() == Some(ref_uri) || g.credentials.iter().any(|c| c.api_key == ref_uri)
    })
}

/// 将指定凭据设为当前活跃组的优先凭据（`[active].credential`）并触发热重载。
pub async fn set_preferred_credential(
    agent: &MinimalAgent,
    group_id: &str,
    label: &str,
) -> HostResult<()> {
    let (mut cfg, catalog) = config::load_config_and_catalog(agent);
    let exists = cfg
        .model_group
        .iter()
        .any(|g| g.id.trim() == group_id.trim() && g.credentials.iter().any(|c| c.label == label));
    if !exists {
        return Err(HostError {
            msg: format!("模型组 '{group_id}' 中不存在凭据 '{label}'"),
        });
    }
    cfg.active.group = Some(group_id.trim().to_string());
    cfg.active.credential = Some(label.to_string());
    config::save_config_and_catalog(agent, cfg, catalog).await
}

/// 从模型组删除一条凭据；若关联了不再被其他地方引用的 `secret://` 条目则同步擦除。
pub async fn remove_group_credential(
    agent: &MinimalAgent,
    group_id: &str,
    label: &str,
) -> HostResult<()> {
    let (mut cfg, mut catalog) = config::load_config_and_catalog(agent);
    let mut removed_secret: Option<String> = None;

    let Some(group) = cfg
        .model_group
        .iter_mut()
        .find(|g| g.id.trim() == group_id.trim())
    else {
        return Err(HostError {
            msg: format!("未找到模型组 '{group_id}'"),
        });
    };

    if let Some(pos) = group.credentials.iter().position(|c| c.label == label) {
        let removed = group.credentials.remove(pos);
        if parse_secret_uri(&removed.api_key).is_some() {
            removed_secret = Some(removed.api_key);
        }
    }

    if cfg.active.group.as_deref() == Some(group_id.trim())
        && cfg.active.credential.as_deref() == Some(label)
    {
        cfg.active.credential = group.credentials.first().map(|c| c.label.clone());
    }

    catalog.reconcile_with_config(&cfg);
    config::save_config_and_catalog(agent, cfg.clone(), catalog).await?;

    if let Some(ref secret_uri) = removed_secret
        && !secret_ref_still_in_use(&cfg, secret_uri)
        && let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir())
    {
        let _ = store.delete_secret_ref(secret_uri);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_llm::QuotaSource;

    #[test]
    fn adding_authorized_credential_migrates_legacy_single_api_key() {
        let mut cfg = ZhuyeConfig::default();
        cfg.model_group.push(ModelGroupSection {
            id: "zhipu".into(),
            endpoint: "openai".into(),
            api_key: Some("legacy.manual".into()),
            base_url: Some("https://open.bigmodel.cn/api/paas/v4".into()),
            ..Default::default()
        });
        let mut catalog = ModelProvidersUiCatalog::default();

        let write = AuthorizedCredentialWrite {
            label: "user@zhipu.cn".into(),
            api_key: "new.key".into(),
            base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
            endpoint: Some("openai"),
            responses_api: None,
            model: Some("glm-4.7".into()),
            auth_mode: None,
            quota: Some(QuotaConfig {
                window_secs: 18000,
                max_tokens: 0,
                check_via: Some(QuotaSource::Zhipu),
            }),
            extra_headers: BTreeMap::new(),
            oauth_secret: None,
            group_base_url_override: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
        };

        let (_, label, _) = apply_authorized_credential_to_config(
            &mut cfg,
            &mut catalog,
            "zhipu",
            None,
            &write,
            true,
        )
        .unwrap();
        assert_eq!(label, "user@zhipu.cn");
        let g = &cfg.model_group[0];
        assert!(g.api_key.is_none());
        assert_eq!(g.credentials.len(), 2);
        assert_eq!(g.credentials[0].label, "default");
        assert_eq!(g.credentials[0].api_key, "legacy.manual");
        assert_eq!(g.credentials[1].label, "user@zhipu.cn");
        assert_eq!(g.credentials[1].api_key, "new.key");
        assert_eq!(
            g.base_url.as_deref(),
            Some("https://open.bigmodel.cn/api/coding/paas/v4")
        );
    }

    #[test]
    fn reauthorizing_same_label_updates_in_place_and_reports_replaced_secret() {
        let mut cfg = ZhuyeConfig::default();
        cfg.model_group.push(ModelGroupSection {
            id: "openai".into(),
            endpoint: "openai".into(),
            credentials: vec![CredentialConfig {
                label: "me@example.com".into(),
                api_key: "secret://oauth/openai/old".into(),
                auth_mode: Some("oauth_openai".into()),
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut catalog = ModelProvidersUiCatalog::default();
        let write = AuthorizedCredentialWrite {
            label: "ME@EXAMPLE.COM".into(),
            api_key: "secret://oauth/openai/new".into(),
            base_url: Some("https://api.openai.com".into()),
            endpoint: Some("openai"),
            responses_api: Some(true),
            model: None,
            auth_mode: Some("oauth_openai".into()),
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: None,
            group_base_url_override: None,
        };
        let (_, _, replaced) = apply_authorized_credential_to_config(
            &mut cfg,
            &mut catalog,
            "openai",
            None,
            &write,
            false,
        )
        .unwrap();
        assert_eq!(replaced.as_deref(), Some("secret://oauth/openai/old"));
        assert_eq!(cfg.model_group[0].credentials.len(), 1);
        assert_eq!(
            cfg.model_group[0].credentials[0].api_key,
            "secret://oauth/openai/new"
        );
    }
}
