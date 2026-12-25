//! 宿主机配置与模型目录事务模块 —— 单源串行化写盘、侧车对账与 `ConfigDiff` 热重载。
//!
//! 外部服务与适配器一律经本模块变更 `ZhuyeConfig` 或 `ModelProvidersUiCatalog`：
//! 1. 持有 `agent.inner.config_write_lock` 保证写盘、内存替换与 `hot_reload_provider_stack`
//!    遵循「配置写锁 → 会话切换锁」唯一全序；
//! 2. 自动归一化 `[sandbox].os_level`；
//! 3. 自动对账或替换 `model-providers-ui.json` 侧车，杜绝双源漂移；
//! 4. 统一落盘至实例所属路径（生产走 `~/.zhuye`，隔离测试走各自 `TempDir`），
//!    消除生产/测试分叉旁路；
//! 5. 根据 `ReloadMode` 触发 `hot_reload_provider_stack`。

use zhuye_config::{ZhuyeConfig, load_from_str};

use crate::error::{HostError, HostResult};
use crate::services::models::ModelProvidersUiCatalog;
use crate::state::MinimalAgent;

/// 配置事务提交后的热重载与报错策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReloadMode {
    /// 执行热重载；若运行时重载失败返回 `Err(HostError)`（配置已落盘且诊断写入 `degraded_reason`）。
    Strict,
    /// 执行热重载；配置落盘后若运行时重载失败仅记录告警并返回成功（诊断写入 `degraded_reason`）。
    BestEffort,
    /// 仅落盘并更新内存快照（适用于每轮动态读取的字段如 `[sandbox].os_level` 与纯 MCP 列表变更）。
    PersistOnly,
}

/// 事务提交时与 `model-providers-ui.json` 侧车的同步方式。
pub(crate) enum CatalogSync {
    /// 仅当 `model_group` / `context_windows` 变更时按新配置对账侧车文件。
    ReconcileFromConfig,
    /// 使用调用方提供的 UI 侧车结构同步回填 `ZhuyeConfig` 并原子覆盖侧车文件。
    Replace(ModelProvidersUiCatalog),
}

/// 闭合回调函数返回值：决定是否需要落盘并提交事务。
pub(crate) enum TxStep<T> {
    Commit(T),
    Unchanged(T),
}

/// 在单一配置事务内执行受检查的变更（若返回 `TxStep::Unchanged` 则跳过写盘与热重载）。
pub(crate) async fn mutate_config_checked<T, F>(
    agent: &MinimalAgent,
    reload: ReloadMode,
    catalog_sync: CatalogSync,
    mutate: F,
) -> HostResult<T>
where
    F: FnOnce(&mut ZhuyeConfig) -> HostResult<TxStep<T>>,
{
    let _config_write = agent.inner.config_write_lock.lock().await;
    let old_cfg = agent.cfg_snapshot();
    let mut new_cfg = old_cfg.clone();

    let out = match mutate(&mut new_cfg)? {
        TxStep::Commit(val) => val,
        TxStep::Unchanged(val) => return Ok(val),
    };

    commit_locked(agent, old_cfg, new_cfg, reload, catalog_sync).await?;
    Ok(out)
}

/// 在单一配置事务内无条件提交一次配置变更。
pub(crate) async fn mutate_config<T, F>(
    agent: &MinimalAgent,
    reload: ReloadMode,
    catalog_sync: CatalogSync,
    mutate: F,
) -> HostResult<T>
where
    F: FnOnce(&mut ZhuyeConfig) -> HostResult<T>,
{
    mutate_config_checked(agent, reload, catalog_sync, |cfg| {
        mutate(cfg).map(TxStep::Commit)
    })
    .await
}

async fn commit_locked(
    agent: &MinimalAgent,
    old_cfg: ZhuyeConfig,
    mut new_cfg: ZhuyeConfig,
    reload: ReloadMode,
    catalog_sync: CatalogSync,
) -> HostResult<()> {
    persist_config_sync(agent, &old_cfg, &mut new_cfg, catalog_sync)?;
    match reload {
        ReloadMode::PersistOnly => Ok(()),
        ReloadMode::BestEffort => {
            if let Some(err) =
                super::reload::hot_reload_provider_stack(agent, &old_cfg, &new_cfg).await
            {
                tracing::warn!("[zhuye-gui] config hot-reload warning after save: {err}");
            }
            Ok(())
        }
        ReloadMode::Strict => {
            if let Some(err) =
                super::reload::hot_reload_provider_stack(agent, &old_cfg, &new_cfg).await
            {
                return Err(HostError {
                    msg: format!("config saved, but runtime reload failed: {err}"),
                });
            }
            Ok(())
        }
    }
}

/// 同步完成配置归一化、UI 目录侧车对账、原子落盘与内存切换，避免大体积局部变量驻留异步状态机。
fn persist_config_sync(
    agent: &MinimalAgent,
    old_cfg: &ZhuyeConfig,
    new_cfg: &mut ZhuyeConfig,
    catalog_sync: CatalogSync,
) -> HostResult<()> {
    new_cfg.sandbox.os_level = Some(crate::domain::sandbox::normalize_os_level(
        new_cfg.sandbox.os_level,
    ));

    // 修复原因/依据：先完成侧车与 config.toml 双方序列化再落盘，且第二文件写入失败时回滚侧车，避免双源漂移。
    let cat_path = agent.inner.host_workspace.providers_catalog_path();
    let cat_payload: Option<Vec<u8>> = match catalog_sync {
        CatalogSync::Replace(catalog) => {
            catalog.sync_to_zhuye_config(new_cfg);
            Some(serde_json::to_vec_pretty(&catalog).map_err(|e| HostError {
                msg: format!("serialize model providers catalog: {e}"),
            })?)
        }
        CatalogSync::ReconcileFromConfig => {
            if old_cfg.model_group != new_cfg.model_group
                || old_cfg.context_windows != new_cfg.context_windows
            {
                let mut catalog = ModelProvidersUiCatalog::load_from(&cat_path);
                if catalog.reconcile_with_config(new_cfg) {
                    Some(serde_json::to_vec_pretty(&catalog).map_err(|e| HostError {
                        msg: format!("serialize model providers catalog: {e}"),
                    })?)
                } else {
                    None
                }
            } else {
                None
            }
        }
    };

    let cfg_path = agent
        .inner
        .host_workspace
        .config_file_path()
        .ok_or_else(|| HostError {
            msg: "no HOME dir for config".into(),
        })?;
    let toml = toml::to_string_pretty(new_cfg).map_err(|e| HostError {
        msg: format!("serialize config: {e}"),
    })?;

    let prev_cat = if cat_payload.is_some() {
        if cat_path.exists() {
            Some(Some(std::fs::read(&cat_path)?))
        } else {
            Some(None)
        }
    } else {
        None
    };

    if let Some(ref bytes) = cat_payload {
        if let Some(parent) = cat_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::persistence::write_atomic(&cat_path, bytes)?;
    }

    if let Some(parent) = cfg_path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        rollback_catalog(&cat_path, prev_cat);
        return Err(err.into());
    }
    if let Err(err) = crate::persistence::write_atomic(&cfg_path, toml.as_bytes()) {
        rollback_catalog(&cat_path, prev_cat);
        return Err(err.into());
    }
    *agent.inner.cfg.write() = new_cfg.clone();

    tracing::info!(
        path = %cfg_path.display(),
        "[zhuye-gui] config committed atomically"
    );
    Ok(())
}

fn rollback_catalog(cat_path: &std::path::Path, prev: Option<Option<Vec<u8>>>) {
    match prev {
        Some(Some(old_bytes)) => {
            let _ = crate::persistence::write_atomic(cat_path, &old_bytes);
        }
        Some(None) => {
            let _ = std::fs::remove_file(cat_path);
        }
        None => {}
    }
}

/// 解析原始 TOML 并提交配置事务（含脱敏占位符还原、侧车对账与 BestEffort 热重载）。
pub(crate) async fn save_config_toml(agent: &MinimalAgent, toml: &str) -> HostResult<()> {
    let mut parsed = load_from_str(toml)?;
    mutate_config(
        agent,
        ReloadMode::BestEffort,
        CatalogSync::ReconcileFromConfig,
        |cfg| {
            crate::services::config::restore_redacted_secrets(&mut parsed, cfg)?;
            *cfg = parsed;
            Ok(())
        },
    )
    .await
}

/// 提交结构化配置与 UI 侧车目录（单事务原子双写并热重载）。
pub(crate) async fn save_config_and_catalog(
    agent: &MinimalAgent,
    new_cfg: ZhuyeConfig,
    catalog: ModelProvidersUiCatalog,
) -> HostResult<()> {
    mutate_config(
        agent,
        ReloadMode::BestEffort,
        CatalogSync::Replace(catalog),
        |cfg| {
            *cfg = new_cfg;
            Ok(())
        },
    )
    .await
}

/// 原子切换 `[active].group`（供 Failover 自动切换与快捷切组调用，触发 Strict 热重载）。
pub(crate) async fn switch_active_group(agent: &MinimalAgent, group_id: &str) -> HostResult<()> {
    let target = group_id.trim().to_string();
    mutate_config_checked(
        agent,
        ReloadMode::Strict,
        CatalogSync::ReconcileFromConfig,
        |cfg| {
            if !cfg.model_group.iter().any(|g| g.id.trim() == target) {
                return Err(HostError {
                    msg: format!("unknown model group: '{target}'"),
                });
            }
            if cfg.active.group.as_deref() == Some(target.as_str()) {
                return Ok(TxStep::Unchanged(()));
            }
            cfg.active.group = Some(target);
            cfg.active.credential = None;
            if let Some(routing) = cfg.routing.as_mut() {
                routing.main.primary = None;
            }
            Ok(TxStep::Commit(()))
        },
    )
    .await
}

/// 在单一写锁事务内原子加载并变更 `(ZhuyeConfig, ModelProvidersUiCatalog)`，落盘后触发热重载。
pub(crate) async fn mutate_config_and_catalog<T, F>(
    agent: &MinimalAgent,
    reload: ReloadMode,
    mutate: F,
) -> HostResult<T>
where
    F: FnOnce(&mut ZhuyeConfig, &mut ModelProvidersUiCatalog) -> HostResult<T>,
{
    let _config_write = agent.inner.config_write_lock.lock().await;
    let old_cfg = agent.cfg_snapshot();
    let (mut cfg, mut catalog) = load_config_and_catalog(agent);
    let out = mutate(&mut cfg, &mut catalog)?;
    commit_locked(agent, old_cfg, cfg, reload, CatalogSync::Replace(catalog)).await?;
    Ok(out)
}

/// 读取并就地对账实例当前的 `(ZhuyeConfig, ModelProvidersUiCatalog)`。
pub(crate) fn load_config_and_catalog(
    agent: &MinimalAgent,
) -> (ZhuyeConfig, ModelProvidersUiCatalog) {
    let mut cfg = agent.cfg_snapshot();
    let cat_path = agent.inner.host_workspace.providers_catalog_path();
    let mut catalog = ModelProvidersUiCatalog::load_from(&cat_path);
    if catalog.reconcile_with_config(&cfg) {
        let _ = catalog.save_to(&cat_path);
    }
    catalog.sync_to_zhuye_config(&mut cfg);
    (cfg, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_config::schema::ModelGroupSection;

    #[tokio::test]
    async fn switch_active_group_persists_and_hot_reloads_model_stack() {
        let agent = MinimalAgent::new_empty_isolated();
        let mut init = ZhuyeConfig::default();
        init.active.group = Some("g1".into());
        init.routing = Some(zhuye_config::schema::RoutingSection {
            main: zhuye_config::schema::SpecSlotConfig {
                primary: Some("g1/gpt-4o".into()),
                ..Default::default()
            },
            ..Default::default()
        });
        init.model_group.push(ModelGroupSection {
            id: "g1".into(),
            endpoint: "openai".into(),
            api_key: Some("sk-1".into()),
            model: Some("gpt-4o".into()),
            ..Default::default()
        });
        init.model_group.push(ModelGroupSection {
            id: "g2".into(),
            endpoint: "anthropic".into(),
            api_key: Some("sk-2".into()),
            model: Some("claude-sonnet-4-5".into()),
            ..Default::default()
        });
        save_config_and_catalog(&agent, init, ModelProvidersUiCatalog::default())
            .await
            .expect("seed two groups");

        switch_active_group(&agent, "g2")
            .await
            .expect("switch_active_group succeeds");

        assert_eq!(
            agent.read_cfg(|c| c.active.group.clone()),
            Some("g2".to_string())
        );
        assert_eq!(
            agent.read_cfg(|c| c.routing.as_ref().and_then(|r| r.main.primary.clone())),
            None,
            "切换活跃模型组必须清空 routing.main.primary，防止旧主模型继续劫持"
        );
        assert_eq!(agent.model_spec(), "g2/claude-sonnet-4-5");
        let persisted = std::fs::read_to_string(
            agent
                .inner
                .host_workspace
                .config_file_path()
                .expect("isolated config path"),
        )
        .expect("config written to isolated disk");
        let reparsed = load_from_str(&persisted).expect("valid config.toml");
        assert_eq!(reparsed.active.group.as_deref(), Some("g2"));
        assert_eq!(
            reparsed
                .routing
                .as_ref()
                .and_then(|r| r.main.primary.as_deref()),
            None
        );

        let mut cfg_for_model = reparsed;
        cfg_for_model.routing = Some(zhuye_config::schema::RoutingSection {
            main: zhuye_config::schema::SpecSlotConfig {
                primary: Some("g1/gpt-4o".into()),
                ..Default::default()
            },
            ..Default::default()
        });
        crate::services::config::apply_model_switch(
            &mut cfg_for_model,
            "g2",
            "claude-opus-4",
            None,
        )
        .expect("apply_model_switch succeeds");
        assert_eq!(
            cfg_for_model
                .routing
                .as_ref()
                .and_then(|r| r.main.primary.as_deref()),
            None
        );
    }

    #[tokio::test]
    async fn switch_active_group_rejects_unknown_group_without_mutating_state() {
        let agent = MinimalAgent::new_empty_isolated();
        let err = switch_active_group(&agent, "does-not-exist")
            .await
            .expect_err("unknown group should fail");
        assert!(err.msg.contains("unknown model group"));
        assert!(
            !agent
                .inner
                .host_workspace
                .config_file_path()
                .expect("path")
                .exists()
        );
    }

    #[tokio::test]
    async fn save_config_and_catalog_writes_both_isolated_files_atomically() {
        let agent = MinimalAgent::new_empty_isolated();
        let mut cfg = ZhuyeConfig::default();
        cfg.model_group.push(ModelGroupSection {
            id: "minimax".into(),
            endpoint: "anthropic".into(),
            api_key: Some("sk-mm".into()),
            model: Some("MiniMax-M2.5".into()),
            ..Default::default()
        });
        cfg.sandbox.os_level = None;
        let catalog = ModelProvidersUiCatalog::default();

        save_config_and_catalog(&agent, cfg, catalog)
            .await
            .expect("save config and catalog");

        let cfg_path = agent.inner.host_workspace.config_file_path().unwrap();
        let cat_path = agent.inner.host_workspace.providers_catalog_path();
        assert!(cfg_path.exists());
        assert!(cat_path.exists());
        assert_eq!(
            agent.read_cfg(|c| c.sandbox.os_level),
            Some(crate::domain::sandbox::normalize_os_level(None))
        );
    }
}
