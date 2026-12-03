//! Config + tool registry 命令。
//!
//! 配置口径随上游「模型组是唯一接入单元」对齐：模型组
//! (`[[model_group]]`)是唯一的接入目标，组 id 即模型 spec 前缀
//! (`<组id>/<model>`)与 registry 池名。旧的固定段(`[anthropic]` /
//! `[openai]` / `[ollama]`)在读入时被上游的 v1→v2 迁移就地转成等价
//! 模型组，写回只有新格式。

use serde::Serialize;
use tauri::State;

use zhuye_config::{default_config_path, load_from_str};

use crate::commands::error::{CommandError, CommandResult};
use crate::state::{AgentStatus, MinimalAgent};

/// 返回 agent 状态快照(ready / has_model / model / workspace / degraded_reason)。
/// 前端用来显示状态徽标 + 引导用户去 Settings 配 API key。
#[tauri::command]
pub async fn zhuye_agent_status(agent: State<'_, MinimalAgent>) -> CommandResult<AgentStatus> {
    Ok(agent.agent_status())
}

/// 返回当前 `~/.zhuye/config.toml` 的 TOML 字符串。Settings 页加载用。
#[tauri::command]
pub async fn zhuye_get_config(agent: State<'_, MinimalAgent>) -> CommandResult<String> {
    let cfg = agent.cfg();
    let toml = toml::to_string_pretty(&*cfg.read()).map_err(|e| CommandError {
        msg: format!("serialize config: {e}"),
    })?;
    Ok(toml)
}

/// 用户级自定义指令文件路径（`<用户数据目录>/AGENTS.md`）。
///
/// 与会话首轮注入的 `AgentsMdHook` 同源：app-core 的
/// `read_agents_md_merged` 会合并用户级与项目级 AGENTS.md 注入首轮上下文，
/// 设置页「个性化」编辑的就是这一份（对所有会话生效）。
fn user_instructions_path() -> CommandResult<std::path::PathBuf> {
    Ok(zhuye_config::data_path_or_relative(&[]).join("AGENTS.md"))
}

/// 读取用户级自定义指令（文件不存在 → 空串，属正常初始态）。
#[tauri::command]
pub async fn zhuye_get_user_instructions() -> CommandResult<String> {
    let path = user_instructions_path()?;
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).map_err(|e| CommandError {
        msg: format!("read user instructions: {e}"),
    })
}

/// 保存用户级自定义指令（原子写，UTF-8）。
#[tauri::command]
pub async fn zhuye_save_user_instructions(content: String) -> CommandResult<()> {
    let path = user_instructions_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::persistence::write_atomic(&path, content.as_bytes())?;
    tracing::info!(path = %path.display(), "user instructions saved");
    Ok(())
}

/// 设置原生菜单 / 托盘语言（随界面语言走）。
///
/// 落盘到桌面偏好 `desktop.json` 的 `menu_locale`,并**立即重建**菜单与
/// 托盘 —— 无需重启即可看到新语言。重启时按落盘值构建,不闪英文。
#[tauri::command]
pub async fn zhuye_set_menu_locale(
    agent: State<'_, MinimalAgent>,
    locale: String,
) -> CommandResult<()> {
    let locale = match locale.as_str() {
        "zh-CN" | "zh" => "zh-CN",
        "en" => "en",
        other => {
            return Err(CommandError {
                msg: format!("unsupported menu locale: {other}"),
            });
        }
    };
    crate::agent_state::AgentState::set_menu_locale(locale).map_err(|e| CommandError {
        msg: format!("persist menu locale: {e}"),
    })?;
    // 重建菜单(缺 app handle 的场景,如能力覆盖层的 mock runtime → 只落盘)。
    if let Some(app) = agent.app_handle() {
        let menu_locale = crate::menu::MenuLocale::from_prefs(Some(locale));
        match crate::menu::build_menu(&app, menu_locale) {
            Ok(menu) => {
                if let Err(e) = app.set_menu(menu) {
                    tracing::warn!("[zhuye-gui] menu rebuild failed: {e}");
                }
            }
            Err(e) => tracing::warn!("[zhuye-gui] menu rebuild build failed: {e}"),
        }
        if let Err(e) = crate::tray::rebuild_tray_menu(&app, menu_locale) {
            tracing::warn!("[zhuye-gui] tray rebuild failed: {e}");
        }
    }
    tracing::info!(locale, "menu locale updated");
    Ok(())
}

/// 新配置写盘 + 热替换共享 cfg(校验由调用方完成)。返回旧快照供调用方
/// 做变更检测(`hot_reload_provider_stack` 需要 old/new 对比)。
///
/// `pub(crate)`:MCP 管理命令也要走同一条落盘路径(改 `[mcp_servers]` 后
/// 落盘 + 换内存快照),避免各自拼一套写盘逻辑。
pub(crate) fn persist_config(
    agent: &MinimalAgent,
    new_cfg: zhuye_config::ZhuyeConfig,
) -> CommandResult<zhuye_config::ZhuyeConfig> {
    let toml = toml::to_string_pretty(&new_cfg).map_err(|e| CommandError {
        msg: format!("serialize config: {e}"),
    })?;
    let path = default_config_path().ok_or_else(|| CommandError {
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

/// 写回 `~/.zhuye/config.toml`。写盘前用 `load_from_str` 校验合法性,
/// 防止坏 TOML 损坏配置;校验通过才覆盖,并热更新共享 cfg。
///
/// `load_from_str` **自带 v1→v2 迁移**(上游保证):旧的固定段
/// (`[anthropic]` / `[openai]` / `[ollama]`)与 `[active].provider`
/// 读入即就地转成等价模型组(`[[model_group]]` + `[active].group`),
/// 迁移幂等 —— 已是新格式的配置读入后不变。写回只输出新格式。
///
/// 模型组相关段(`active` / `model_group` / `routing` / `model_discovery`)
/// 变化时,进一步重建 ModelRegistry + QuotaTracker 并强制重绑当前会话
/// (见 `state/reload.rs`)—— coding plan 的新增/切换**无需重启**即对
/// 运行中的会话生效。hooks 段变更也会重绑当前会话;其余段落仍只热更新 cfg,
/// 由各自的重载机制接管。
#[tauri::command]
pub async fn zhuye_save_config(agent: State<'_, MinimalAgent>, toml: String) -> CommandResult<()> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    // 1. 校验:能否解析回 ZhuyeConfig(顺带跑上游的 v1→v2 迁移)。
    let mut new_cfg = load_from_str(&toml)?;
    // 1.5 `[sandbox].os_level` 归一:核心 schema 是 `Option<bool>`,解析后
    //     即可区分「没写」(None)与「写了 false」(Some(false))。没写
    //     → 走核心基线(默认要求 OS sandbox),不因一次保存把沙箱静默关掉;
    //     显式写了 → 尊重用户的显式表态。归一后恒为 Some(有效值)。
    new_cfg.sandbox.os_level = Some(zhuye_app_core::sandbox::normalize_os_level(
        new_cfg.sandbox.os_level,
    ));
    // 2. 写盘 + 热更新共享 cfg(保留旧快照供变更检测)。
    let old_cfg = persist_config(&agent, new_cfg.clone())?;
    // 3. 模型组栈变化 → 重建 registry/tracker + 重绑当前会话。
    //    模型解析失败(`model = "free"` 这类动态值挑不到模型)时,配置**已
    //    写盘**(保存本身成功),失败原因进 `agent_status.degraded_reason`
    //    —— 状态栏黄点可见。这里不把保存报成失败(那会误导用户重试)。
    if let Some(err) =
        crate::state::reload::hot_reload_provider_stack(&agent, &old_cfg, &new_cfg).await
    {
        tracing::warn!("[zhuye-gui] model group reload failed after save: {err}");
    }
    Ok(())
}

/// 运行中切换模型 / 钉住模型组内的 coding plan(spec = `{组id}/{model}`)。
///
/// 协议 `Op` 没有 SetModel —— 模型 spec 在配置层解析
/// (`resolved_model_spec()` = env > 被钉住条目 model > 组级 model),
/// 因此走与 ModelsView 切 coding plan 相同的路径:改 `[active].group`
/// + `[active].credential` + 条目/组级 model → 写盘 →
/// `hot_reload_provider_stack`(重建 registry + 强制重绑当前会话),
/// 下一个 turn 立即生效。
///
/// `group` 值域:**必须是已声明的模型组 id**(`[[model_group]]` 的 `id`)——
/// 模型组是唯一的接入单元,组 id 直接注册为 registry 池名。未知组 id
/// 报错并列出当前可用组 id。
///
/// `label` = 要钉住的组内凭据(`[[<组id>.credentials]]` 的 label):
/// - `Some(非空)`:写入 `[active].credential`;model 写入该条目自身的
///   `model` 字段(与前端 plan 编辑器同源,条目 model 优先于组级)。
///   条目不存在时报错,防止钉住指向空处静默失效。
/// - `None`/空串:不钉住(清除 `[active].credential`),model 写组级
///   `model`。
///
/// `model` 传空串 = 清除对应位置的 model 覆盖。返回解析后的完整 spec;
/// 无任何显式 model 时返回空串(诚实缺失,由 UI 显示"未配置模型")。
#[tauri::command]
pub async fn zhuye_set_model(
    agent: State<'_, MinimalAgent>,
    group: String,
    model: String,
    label: Option<String>,
) -> CommandResult<String> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    let group = group.trim().to_string();
    // 值域校验:必须是已声明的模型组 id(组 id 直接注册为池名)。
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
        return Err(CommandError {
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
    let old_cfg = persist_config(&agent, new_cfg.clone())?;
    // 模型解析失败(`model = "free"` 这类动态值挑不到模型)→ 如实报错给
    // 前端(配置已写盘,但请求会用不了这个模型)。
    if let Some(err) =
        crate::state::reload::hot_reload_provider_stack(&agent, &old_cfg, &new_cfg).await
    {
        return Err(CommandError {
            msg: format!("model group reload failed: {err}"),
        });
    }
    // 返回**已解析**的 spec —— `model = "free"` 这类动态值在热重载阶段已
    // 解析成真实 id(不是占位串 `"<组id>/free"`)。没配 model 时返回空串
    // (诚实缺失,由 UI 显示"未配置模型")。
    let spec = match agent.model_spec().as_str() {
        "stub/test" => String::new(),
        s => s.to_string(),
    };
    tracing::info!("[zhuye-gui] model switched to '{spec}' (hot-reloaded)");
    Ok(spec)
}

/// `zhuye_set_model` 的纯函数核心(便于无 Tauri State 单测)。
///
/// 组语义:写 `[active].group`;model 写组级 `model` 或被钉住条目的
/// `model`;`label` 缺省 → 清掉 `[active].credential`(不钉凭据)。
fn apply_model_switch(
    cfg: &mut zhuye_config::ZhuyeConfig,
    group: &str,
    model: &str,
    label: Option<&str>,
) -> CommandResult<()> {
    let group_id = group.trim();
    cfg.active.group = Some(group_id.to_string());
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    cfg.active.credential = label.map(str::to_string);
    let model_opt = (!model.trim().is_empty()).then(|| model.trim().to_string());
    // 模型组:组 id 已由调用方校验为配置中存在的组 id。
    // label 命中组内 credentials → 写条目 model;
    // 显式钉住却找不到条目 → 报错;未钉住 → 写组级 model。
    let section = cfg
        .model_group
        .iter_mut()
        .find(|g| g.id.trim() == group_id)
        .ok_or_else(|| CommandError {
            msg: format!("model group '{group_id}' not found"),
        })?;
    apply_section_model(
        &mut section.credentials,
        &mut section.model,
        label,
        model_opt,
    )
}

/// 把 model 写到正确的层级:钉住条目(`label` 命中组内 credentials)写条目
/// 自身;组级隐式凭据(label = "default" 无数组条目)或未传 label 写组级。
/// 显式钉住却找不到条目 → 报错,避免 `[active].credential` 指向空处静默失效。
fn apply_section_model(
    credentials: &mut [zhuye_config::CredentialConfig],
    section_model: &mut Option<String>,
    label: Option<&str>,
    model_opt: Option<String>,
) -> CommandResult<()> {
    if let Some(entry) = label.and_then(|l| credentials.iter_mut().find(|c| c.label == l)) {
        entry.model = model_opt;
        return Ok(());
    }
    if let Some(l) = label {
        if l != "default" {
            return Err(CommandError {
                msg: format!("credential label '{l}' not found in model group"),
            });
        }
        // "default" = 组级 `api_key` 隐式凭据(无数组条目):
        // builder 把它 wrap 成 label="default" 的池条目,钉住依然成立,
        // model 走组级。
    }
    *section_model = model_opt;
    Ok(())
}

/// 列出当前 ToolRegistry 中所有工具(name + description)。
/// 前端 Settings / Skills 页展示可用工具列表用。
#[tauri::command]
pub async fn zhuye_list_tools(agent: State<'_, MinimalAgent>) -> CommandResult<Vec<ToolInfo>> {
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
    Ok(out)
}

/// 单个工具的 name + description。
#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

// ── Coding plan 余量查询 ─────────────────────────────────────────

/// coding plan 余量快照(序列化给前端)。字段对齐 `zhuye_llm::QuotaSnapshot`,
/// 仅把 `resets_at` 从 `DateTime<Utc>` 转成 RFC3339 字符串。
#[derive(Debug, Clone, Serialize)]
pub struct PlanQuotaSnapshot {
    /// 查询是否成功。`false` = 鉴权/解析等确定性失败(或网络瞬时失败),
    /// 原因见 `error`。
    pub success: bool,
    pub error: Option<String>,
    /// 主窗口已用百分比 0-100(厂商未返回为 null)。
    pub utilization: Option<f64>,
    /// 剩余 token 绝对值(Kimi 等直接给 remaining;百分比型厂商为 null)。
    pub remaining_tokens: Option<u64>,
    /// 窗口上限 token 绝对值。
    pub max_tokens: Option<u64>,
    /// 窗口重置时间(RFC3339;厂商未返回为 null)。
    pub resets_at: Option<String>,
    /// v1.12 智能切换:钱包余额(按量付费厂商,单位随 `currency`);
    /// 套餐窗口类厂商为 null。
    pub balance: Option<f64>,
    /// 钱包余额币种(如 "CNY" / "USD")。
    pub currency: Option<String>,
}

/// 把 `check_via` 字符串(`kimi | zhipu | minimax | zenmux | …`,与
/// `zhuye_config::QuotaSource` 的 snake_case 序列化一致)解析成 provider 实例。
/// 复用 `state::quota::make_provider` 的同一份映射;`None`(火山/Anthropic/
/// OpenAI usage 暂未实现)报错给前端,而非静默走本地统计。
fn make_quota_provider(
    check_via: &str,
) -> Result<std::sync::Arc<dyn zhuye_llm::QuotaProvider>, CommandError> {
    if check_via.is_empty() {
        return Err(CommandError {
            msg: "check_via is empty — set quota.check_via on the plan first".into(),
        });
    }
    let src: zhuye_config::QuotaSource =
        serde_json::from_value(serde_json::Value::String(check_via.to_string())).map_err(|_| {
            CommandError {
                msg: format!("unknown check_via: {check_via}"),
            }
        })?;
    crate::state::quota::make_provider(&src).ok_or_else(|| CommandError {
        msg: format!(
            "quota query via '{check_via}' is not implemented yet (volcengine needs AK/SK signing; \
             anthropic_usage / open_a_i_usage need OAuth credentials)"
        ),
    })
}

/// 查询指定 coding plan 的剩余额度(对着厂商用量 API,端点与 cc-switch 一致:
/// Kimi `/coding/v1/usages`、智谱 `/api/monitor/usage/quota/limit`、
/// MiniMax `/coding_plan/remains`、ZenMux base_url)。查询本体在
/// `zhuye_llm` 的 `QuotaProvider` 实现里,与运行时 failover 判定共用。
///
/// 配额声明挂在**模型组内的凭据条目**上(`[[<组id>.credentials]]` 的
/// `[quota]` 子表)—— 组 id 即 registry 池名,运行时按「组 id → 组内
/// 凭据 → quota 配置」收集(见 `state/quota.rs::build_quota_tracker`)。
///
/// 传显式 `base_url` / `api_key` 而非 (组 id, label):前端编辑中的未保存
/// 表单也能直接试查,无需先落盘。网络瞬时失败同样折叠为
/// `success=false`——对手动查询而言展示层处理方式相同。
#[tauri::command]
pub async fn zhuye_query_plan_quota(
    base_url: String,
    api_key: String,
    check_via: String,
) -> CommandResult<PlanQuotaSnapshot> {
    let provider = make_quota_provider(&check_via)?;
    let snapshot = match provider.query(&base_url, &api_key).await {
        Ok(s) => s,
        Err(e) => {
            // 瞬时失败(网络/读体超时)对 UI 与确定性失败同形:success=false + error。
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
