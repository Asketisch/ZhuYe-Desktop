//! 配置、工具列表与编码套餐（Coding plan）配额查询服务。

use serde::Serialize;

use zhuye_config::{default_config_path, load_from_str};

use crate::error::{HostError, HostResult};
use crate::state::{AgentStatus, MinimalAgent};

/// 单个工具的 name + description。
#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// coding plan 余量快照（对齐 `zhuye_llm::QuotaSnapshot`）。
#[derive(Debug, Clone, Serialize)]
pub struct PlanQuotaSnapshot {
    pub success: bool,
    pub error: Option<String>,
    pub utilization: Option<f64>,
    pub remaining_tokens: Option<u64>,
    pub max_tokens: Option<u64>,
    pub resets_at: Option<String>,
    pub balance: Option<f64>,
    pub currency: Option<String>,
}

/// 返回 agent 状态快照（ready / has_model / model / workspace / degraded_reason）。
pub fn agent_status(agent: &MinimalAgent) -> AgentStatus {
    agent.agent_status()
}

/// 返回当前 `~/.zhuye/config.toml` 的 TOML 字符串。
pub fn get_config(agent: &MinimalAgent) -> HostResult<String> {
    let cfg = agent.cfg();
    toml::to_string_pretty(&*cfg.read()).map_err(|e| HostError {
        msg: format!("serialize config: {e}"),
    })
}

fn user_instructions_path() -> std::path::PathBuf {
    zhuye_config::data_path_or_relative(&[]).join("AGENTS.md")
}

/// 读取用户级自定义指令（`<用户数据目录>/AGENTS.md`）。
pub fn get_user_instructions() -> HostResult<String> {
    let path = user_instructions_path();
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).map_err(|e| HostError {
        msg: format!("read user instructions: {e}"),
    })
}

/// 保存用户级自定义指令（原子写，UTF-8）。
pub fn save_user_instructions(content: &str) -> HostResult<()> {
    let path = user_instructions_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::persistence::write_atomic(&path, content.as_bytes())?;
    tracing::info!(path = %path.display(), "user instructions saved");
    Ok(())
}

/// 校验并持久化桌面菜单/界面语言到 `desktop.json`，返回规范化后的 locale（`"zh-CN"` 或 `"en"`）。
pub fn persist_menu_locale(locale: &str) -> HostResult<&'static str> {
    let normalized = match locale {
        "zh-CN" | "zh" => "zh-CN",
        "en" => "en",
        other => {
            return Err(HostError {
                msg: format!("unsupported menu locale: {other}"),
            });
        }
    };
    crate::agent_state::AgentState::set_menu_locale(normalized).map_err(|e| HostError {
        msg: format!("persist menu locale: {e}"),
    })?;
    tracing::info!(locale = normalized, "menu locale updated");
    Ok(normalized)
}

/// 将新配置原子写盘并热替换共享 cfg；返回旧配置快照供差量重载对比。
pub fn persist_config(
    agent: &MinimalAgent,
    new_cfg: zhuye_config::ZhuyeConfig,
) -> HostResult<zhuye_config::ZhuyeConfig> {
    let toml = toml::to_string_pretty(&new_cfg).map_err(|e| HostError {
        msg: format!("serialize config: {e}"),
    })?;
    let path = default_config_path().ok_or_else(|| HostError {
        msg: "no HOME dir for config".into(),
    })?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::persistence::write_atomic(&path, toml.as_bytes())?;
    let old_cfg = {
        let cfg_arc = agent.cfg();
        let mut guard = cfg_arc.write();
        std::mem::replace(&mut *guard, new_cfg)
    };
    tracing::info!(
        "[zhuye-gui] config saved to {} (hot-reloaded in-memory)",
        path.display()
    );
    Ok(old_cfg)
}

/// 校验、写盘并热重载 `~/.zhuye/config.toml`。
pub async fn save_config(agent: &MinimalAgent, toml: &str) -> HostResult<()> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    let mut new_cfg = load_from_str(toml)?;
    new_cfg.sandbox.os_level = Some(zhuye_app_core::sandbox::normalize_os_level(
        new_cfg.sandbox.os_level,
    ));
    let old_cfg = persist_config(agent, new_cfg.clone())?;
    if let Some(err) =
        crate::state::reload::hot_reload_provider_stack(agent, &old_cfg, &new_cfg).await
    {
        tracing::warn!("[zhuye-gui] model group reload failed after save: {err}");
    }
    Ok(())
}

/// 运行中切换模型 / 钉住模型组内的 coding plan，返回解析后的完整 spec。
pub async fn set_model(
    agent: &MinimalAgent,
    group: String,
    model: String,
    label: Option<String>,
) -> HostResult<String> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    let group = group.trim().to_string();
    let declared: Vec<String> = {
        let cfg_lock = agent.cfg();
        let cfg = cfg_lock.read();
        cfg.model_group
            .iter()
            .map(|g| g.id.trim().to_string())
            .filter(|id| !id.is_empty())
            .collect()
    };
    if !declared.iter().any(|id| id == &group) {
        return Err(HostError {
            msg: if declared.is_empty() {
                format!(
                    "unknown model group: '{group}' (no model group declared in [[model_group]])"
                )
            } else {
                format!(
                    "unknown model group: '{group}' (available model groups: {}; \
                     declare groups in [[model_group]])",
                    declared.join(", ")
                )
            },
        });
    }
    let mut new_cfg = agent.cfg().read().clone();
    apply_model_switch(&mut new_cfg, &group, &model, label.as_deref())?;
    let old_cfg = persist_config(agent, new_cfg.clone())?;
    if let Some(err) =
        crate::state::reload::hot_reload_provider_stack(agent, &old_cfg, &new_cfg).await
    {
        return Err(HostError {
            msg: format!("model group reload failed: {err}"),
        });
    }
    let spec = match agent.model_spec().as_str() {
        "stub/test" => String::new(),
        s => s.to_string(),
    };
    tracing::info!("[zhuye-gui] model switched to '{spec}' (hot-reloaded)");
    Ok(spec)
}

/// 将目标模型组/凭据与模型覆盖写入配置结构（纯函数，便于单测）。
pub fn apply_model_switch(
    cfg: &mut zhuye_config::ZhuyeConfig,
    group: &str,
    model: &str,
    label: Option<&str>,
) -> HostResult<()> {
    let group_id = group.trim();
    cfg.active.group = Some(group_id.to_string());
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    cfg.active.credential = label.map(str::to_string);
    let model_opt = (!model.trim().is_empty()).then(|| model.trim().to_string());
    let section = cfg
        .model_group
        .iter_mut()
        .find(|g| g.id.trim() == group_id)
        .ok_or_else(|| HostError {
            msg: format!("model group '{group_id}' not found"),
        })?;
    apply_section_model(
        &mut section.credentials,
        &mut section.model,
        label,
        model_opt,
    )
}

fn apply_section_model(
    credentials: &mut [zhuye_config::CredentialConfig],
    section_model: &mut Option<String>,
    label: Option<&str>,
    model_opt: Option<String>,
) -> HostResult<()> {
    if let Some(entry) = label.and_then(|l| credentials.iter_mut().find(|c| c.label == l)) {
        entry.model = model_opt;
        return Ok(());
    }
    if let Some(l) = label
        && l != "default"
    {
        return Err(HostError {
            msg: format!("credential label '{l}' not found in model group"),
        });
    }
    *section_model = model_opt;
    Ok(())
}

/// 列出当前 `ToolRegistry` 中所有工具（name + description，按名称排序）。
pub fn list_tools(agent: &MinimalAgent) -> Vec<ToolInfo> {
    let tools = agent.tools();
    let mut out: Vec<ToolInfo> = tools
        .list()
        .into_iter()
        .filter_map(|name| {
            let t = tools.get(&name)?;
            Some(ToolInfo {
                name,
                description: t.description().to_string(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 把 `check_via` 字符串映射为 `QuotaProvider` 实例。
pub fn make_quota_provider(
    check_via: &str,
) -> HostResult<std::sync::Arc<dyn zhuye_llm::QuotaProvider>> {
    if check_via.is_empty() {
        return Err(HostError {
            msg: "check_via is empty — set quota.check_via on the plan first".into(),
        });
    }
    let src: zhuye_config::QuotaSource =
        serde_json::from_value(serde_json::Value::String(check_via.to_string())).map_err(|_| {
            HostError {
                msg: format!("unknown check_via: {check_via}"),
            }
        })?;
    crate::state::quota::make_provider(&src).ok_or_else(|| HostError {
        msg: format!(
            "quota query via '{check_via}' is not implemented yet (volcengine needs AK/SK signing; \
             anthropic_usage / open_a_i_usage need OAuth credentials)"
        ),
    })
}

/// 查询指定 coding plan 的剩余额度。
pub async fn query_plan_quota(
    base_url: &str,
    api_key: &str,
    check_via: &str,
) -> HostResult<PlanQuotaSnapshot> {
    let provider = make_quota_provider(check_via)?;
    let snapshot = match provider.query(base_url, api_key).await {
        Ok(s) => s,
        Err(e) => {
            return Ok(PlanQuotaSnapshot {
                success: false,
                error: Some(e.to_string()),
                utilization: None,
                remaining_tokens: None,
                max_tokens: None,
                resets_at: None,
                balance: None,
                currency: None,
            });
        }
    };
    tracing::info!(
        check_via = %check_via,
        success = snapshot.success,
        utilization = ?snapshot.utilization,
        "plan quota queried"
    );
    Ok(PlanQuotaSnapshot {
        success: snapshot.success,
        error: snapshot.error,
        utilization: snapshot.utilization,
        remaining_tokens: snapshot.remaining_tokens,
        max_tokens: snapshot.max_tokens,
        resets_at: snapshot.resets_at.map(|dt| dt.to_rfc3339()),
        balance: snapshot.balance,
        currency: snapshot.currency,
    })
}

#[cfg(test)]
mod tests;
