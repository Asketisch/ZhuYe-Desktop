//! 插件运行时接线 —— Plugin v2（磁盘插件 + `ModelRoutingPlugin` + `[plugins.config]` + 用户 commands 目录）。
//!
//! 保留既有生命周期设计：挂载与线程同寿。换绑时若旧线程只是退居后台，停放其 runtime；
//! 线程真正关闭或同会话重建时才 `reload_plugins_v2` 清空；
//! submit 边界通过 [`expand_submission`] 把 `/command` 展开为命令正文。

#[cfg(any(windows, test))]
mod deliverables;
pub(crate) mod plugin_hooks;
pub(crate) mod plugin_status;
pub(crate) mod prompt_guard;
pub(crate) mod web_search;

pub mod expand;
pub mod mount;
pub(crate) mod retain;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_hooks::HookEngine;
use zhuye_llm::{SharedModelRegistry, SharedQuotaTracker};
use zhuye_mcp::McpConnectionManager;
use zhuye_plugin::{
    PluginBootstrapOptions, PluginReloadOptions, RuntimePlugin, SharedPluginRuntime,
    bootstrap_plugins_v2, reload_plugins_v2,
};
use zhuye_protocol::ThreadId;
use zhuye_subagent::SubAgentFactory;

use super::MinimalAgent;

pub use expand::expand_submission;
pub use mount::{PluginMount, spawn_mount};

/// 将有效插件 ID 规范化并去重；保留无效值以便上游报告配置错误。
pub fn canonical_enabled(enabled: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    enabled
        .iter()
        .map(|id| {
            zhuye_plugin::PluginId::parse_user_input(id)
                .map_or_else(|_| id.clone(), |parsed| parsed.to_string())
        })
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

/// 把门控型 bundled 插件工具门（`web_search` / `notebook_edit` / `deferred_call` / `goal-queue` 的
/// `queue`）同步到共享 `ToolRegistry` —— 按**当前配置**即时 register/unregister。
#[cfg(test)]
pub(crate) fn apply_bundled_tool_gates(agent: &MinimalAgent) {
    let cfg = agent.inner.cfg.read().clone();
    apply_bundled_tool_gates_with_cfg(agent, &cfg);
}

/// 使用指定配置快照同步门控型 bundled 插件工具门。
pub fn apply_bundled_tool_gates_with_cfg(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    let mut gates = zhuye_plugin::bundled_tool_gates_with_profile(
        cfg.plugins.profile,
        &cfg.plugins.enabled_plugins,
        &cfg.plugins.disabled_plugins,
    );
    // web_search 额外要求 API key（配置或进程环境）：没有 key 时不注册，避免空报错。
    gates.web_search = gates.web_search && super::web_search::key_configured(cfg);
    let tools = agent.tools();
    sync_gated_tool(&tools, "web_search", gates.web_search, || {
        Arc::new(zhuye_tools::builtins::WebSearchTool::new())
    });
    sync_gated_tool(&tools, "notebook_edit", gates.notebook_edit, || {
        Arc::new(zhuye_tools::builtins::NotebookEditTool)
    });
    sync_gated_tool(
        &tools,
        zhuye_tools::builtins::meta::deferred_call::DEFERRED_CALL_TOOL_NAME,
        gates.tool_defer,
        || {
            Arc::new(
                zhuye_tools::builtins::meta::deferred_call::DeferredCallTool::new(tools.clone()),
            )
        },
    );
    // goal-queue 的模型侧 `queue` / `goal` 工具随插件开关即时接线 / 撤除:
    // 队列 driver 绑定当前前台线程,故单独走 `exec_tools` 的同步入口。
    super::exec_tools::sync_goal_queue(agent, cfg);
}

fn sync_gated_tool<F>(tools: &Arc<zhuye_tools::ToolRegistry>, name: &str, gate_on: bool, make: F)
where
    F: FnOnce() -> Arc<dyn zhuye_tools::Tool>,
{
    let registered = tools.get(name).is_some();
    match (gate_on, registered) {
        (true, false) => tools.register(make()),
        (false, true) => {
            tools.unregister(name);
        }
        _ => {}
    }
}

/// 构造当前配置与会话上下文下的进程内 `RuntimePlugin` 清单（统一委托上游 `zhuye_session`）。
pub fn build_runtime_plugins(
    cfg: &zhuye_config::ZhuyeConfig,
    model: &str,
    quota_tracker: Option<SharedQuotaTracker>,
    thread: Option<&AgentThread>,
    memory_editor: Option<Arc<dyn zhuye_memory::storage::editor::MemoryEditor>>,
    initial_prompt_selection: Option<zhuye_protocol::PromptSelection>,
    initial_goal_state: Option<(zhuye_protocol::GoalState, bool)>,
) -> Vec<Arc<dyn RuntimePlugin>> {
    let mut plugins =
        zhuye_session::default_runtime_plugins(zhuye_session::DefaultRuntimePluginContext {
            cfg,
            model: Some(model),
            quota_tracker,
            enabled_plugins: &cfg.plugins.enabled_plugins,
            background_watch_policy: thread.map(AgentThread::background_watch_policy),
            side_channel_driver: thread
                .and_then(|t| t.config().side_channel_driver.clone())
                .map(Arc::new),
            spill_registry: thread.map(AgentThread::spill_registry),
            nested_executor: thread.map(AgentThread::nested_tool_executor),
            memory_editor,
            initial_prompt_selection,
        });
    if initial_goal_state.is_some() {
        let goal_plugin: Arc<dyn RuntimePlugin> = Arc::new(
            zhuye_session::goal_mode_plugin_from_config(cfg, initial_goal_state),
        );
        if let Some(slot) = plugins.iter_mut().find(|p| p.name() == "goal-mode") {
            *slot = goal_plugin;
        } else {
            plugins.push(goal_plugin);
        }
    }
    #[cfg(windows)]
    if let Some(slot) = plugins.iter_mut().find(|p| p.name() == "deliverables") {
        *slot = Arc::new(deliverables::DesktopDeliverablesPlugin::new());
    }
    plugins
}

/// 收集用户级 slash 命令扫描目录（`<workspace>/.zhuye/commands` 与 `$ZHUYE_HOME/commands`）。
pub fn user_command_dirs(workspace: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![workspace.join(".zhuye").join("commands")];
    if let Some(data_commands) = zhuye_config::paths::data_path(&["commands"]) {
        dirs.push(data_commands);
    }
    dirs
}

pub(crate) async fn register_user_commands_for(runtime: &SharedPluginRuntime, workspace: &Path) {
    let dirs = user_command_dirs(workspace);
    let mounted = {
        let guard = runtime.lock().await;
        guard.as_ref().map(|rt| rt.register_user_commands(&dirs))
    };
    if let Some(count) = mounted
        && count > 0
    {
        tracing::info!(count, "mounted user slash commands into PluginRuntime");
    }
}

#[derive(Clone)]
pub struct PluginRuntimeContext {
    pub(crate) workspace: PathBuf,
    pub(crate) session_id: ThreadId,
    pub(crate) model_registry: SharedModelRegistry,
    pub(crate) tools: Arc<zhuye_tools::ToolRegistry>,
    pub(crate) hooks: Arc<HookEngine>,
    pub(crate) mcp: Arc<McpConnectionManager>,
    pub(crate) skills: Arc<zhuye_skills::SkillsCatalog>,
    pub(crate) factory: Arc<SubAgentFactory>,
    pub(crate) event_tx: tokio::sync::mpsc::Sender<zhuye_protocol::Event>,
    pub status: Arc<super::plugin_status::PluginStatus>,
    pub owner: std::sync::Weak<AgentThread>,
    pub(crate) bridge: Arc<super::plugin_hooks::PluginHookBridge>,
    pub(crate) memory_editor: Option<Arc<dyn zhuye_memory::storage::editor::MemoryEditor>>,
}

pub(crate) fn empty_reload_options() -> PluginReloadOptions {
    PluginReloadOptions {
        reload_mode: zhuye_plugin::PluginReloadMode::Immediate,
        ..Default::default()
    }
}

/// 克隆插件配置并强制关闭 `model-routing` 插件内部的 `smart_switch_polling`，
/// 由宿主 `state/quota/smart_switch.rs` 单点托管轮询，避免每次切会话/重绑都重复首帧广播 `GroupDrained`。
pub(crate) fn disable_plugin_smart_switch_polling(
    configs: &std::collections::HashMap<String, serde_json::Value>,
) -> std::collections::HashMap<String, serde_json::Value> {
    let mut out = configs.clone();
    for key in ["model-routing", "model-routing@inline"] {
        let entry = out
            .entry(key.to_string())
            .or_insert_with(|| serde_json::json!({}));
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(
                "smart_switch_polling".to_string(),
                serde_json::Value::Bool(false),
            );
        } else {
            *entry = serde_json::json!({ "smart_switch_polling": false });
        }
    }
    out
}

/// 按受影响配置段增量同步 Plugin v2 运行时，按需保留会话级提示词选择并刷新 `GoalModePlugin`。
/// 调用方持有 `plugin_mount_lock`。
#[allow(clippy::too_many_arguments)]
pub async fn reload_plugins_v2_with_scope(
    agent: &MinimalAgent,
    cfg: &zhuye_config::ZhuyeConfig,
    routing_changed: bool,
    prompts_changed: bool,
    goal_changed: bool,
    sanitize_changed: bool,
    preserved_prompt_selection: Option<zhuye_protocol::PromptSelection>,
    preserved_goal_state: Option<(zhuye_protocol::GoalState, bool)>,
) -> anyhow::Result<()> {
    reload_plugins_v2_with_scope_bounded(
        agent,
        cfg,
        routing_changed,
        prompts_changed,
        goal_changed,
        sanitize_changed,
        preserved_prompt_selection,
        preserved_goal_state,
        crate::state::reload::PLUGIN_READY_TIMEOUT,
    )
    .await
}

/// 同 [`reload_plugins_v2_with_scope`]，但对 `reload_gate` 写锁等待施加上限。
/// 调用方持有 `plugin_mount_lock`。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn reload_plugins_v2_with_scope_bounded(
    agent: &MinimalAgent,
    cfg: &zhuye_config::ZhuyeConfig,
    routing_changed: bool,
    prompts_changed: bool,
    goal_changed: bool,
    sanitize_changed: bool,
    preserved_prompt_selection: Option<zhuye_protocol::PromptSelection>,
    preserved_goal_state: Option<(zhuye_protocol::GoalState, bool)>,
    gate_timeout: std::time::Duration,
) -> anyhow::Result<()> {
    let enabled = canonical_enabled(&cfg.plugins.enabled_plugins);
    let context = agent.inner.plugin_runtime_context.lock().clone();
    let Some(context) = context else {
        return Ok(());
    };
    let _gate = tokio::time::timeout(gate_timeout, context.bridge.reload_gate.write())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "插件钩子忙，未在 {} 秒内让出重载门禁",
                gate_timeout.as_secs()
            )
        })?;
    let shared = agent.plugin_runtime();
    if let Err(error) = agent.inner.hook_store.apply_disabled(&HookEngine::new()) {
        reload_plugins_v2(&shared, empty_reload_options()).await;
        context.status.clear().await?;
        return Err(error);
    }
    if let Err(error) = context.status.retain_enabled(&enabled).await {
        reload_plugins_v2(&shared, empty_reload_options()).await;
        return Err(error);
    }
    let model = agent.model_spec();
    let quota_tracker = agent.inner.quota_tracker.lock().clone();
    let preserve_session_prompt = prompts_changed && preserved_prompt_selection.is_some();
    let mut updated_runtime_plugins = zhuye_session::reload_runtime_plugins(
        cfg,
        Some(&model),
        quota_tracker,
        &enabled,
        routing_changed,
        prompts_changed && !preserve_session_prompt,
        sanitize_changed,
    );
    if preserve_session_prompt {
        updated_runtime_plugins.push(Arc::new(
            zhuye_session::bundled_plugins::SmartPromptPlugin::new()
                .with_default_selection(cfg.prompts.clone())
                .with_initial_selection(preserved_prompt_selection),
        ));
    }
    if goal_changed || preserved_goal_state.is_some() {
        updated_runtime_plugins.push(Arc::new(zhuye_session::goal_mode_plugin_from_config(
            cfg,
            preserved_goal_state,
        )));
    }
    reload_plugins_v2(
        &shared,
        PluginReloadOptions {
            enabled_plugins: enabled,
            disabled_plugins: cfg.plugins.disabled_plugins.clone(),
            plugin_configs: disable_plugin_smart_switch_polling(&cfg.plugins.config),
            profile: Some(cfg.plugins.profile),
            updated_runtime_plugins,
            ..Default::default()
        },
    )
    .await;
    register_user_commands_for(&shared, &context.workspace).await;
    if let Err(error) = agent.inner.hook_store.apply_disabled(&context.hooks) {
        reload_plugins_v2(&shared, empty_reload_options()).await;
        context.status.clear().await?;
        return Err(error);
    }
    if let Some(owner) = context.owner.upgrade() {
        crate::state::plugin_hooks::sync_plan_mode_gate_marker(
            &owner.hook_engine(),
            &context.hooks,
        );
    }
    Ok(())
}

/// 安装/卸载插件清单变更后，重建 Plugin v2 运行时以读取最新磁盘插件表。
/// 调用方持有 `plugin_mount_lock`。
pub async fn refresh_installed_plugins(agent: &MinimalAgent) -> anyhow::Result<()> {
    let context = agent.inner.plugin_runtime_context.lock().clone();
    let Some(context) = context else {
        return Ok(());
    };
    let _gate = context.bridge.reload_gate.write().await;
    let cfg = agent.inner.cfg.read().clone();
    let enabled = canonical_enabled(&cfg.plugins.enabled_plugins);
    let shared = agent.plugin_runtime();
    reload_plugins_v2(&shared, empty_reload_options()).await;
    context.status.clear().await?;
    agent.inner.hook_store.apply_disabled(&HookEngine::new())?;

    let model = agent.model_spec();
    let quota_tracker = agent.inner.quota_tracker.lock().clone();
    let owner_thread = context.owner.upgrade().or_else(|| agent.current_thread());
    let preserved_prompt = owner_thread
        .as_deref()
        .and_then(crate::state::reload::read_smart_prompt_snapshot)
        .map(|snap| snap.selection);
    let preserved_goal = owner_thread
        .as_deref()
        .and_then(crate::state::reload::goal::read_goal_snapshot)
        .map(|snap| (snap, false));
    let sinks = owner_thread
        .as_deref()
        .map(zhuye_session::thread_plugin_sinks);
    let extra = owner_thread
        .as_deref()
        .map(|thread| {
            zhuye_session::thread_runtime_plugin_extras_with_selection(
                thread,
                &cfg,
                preserved_prompt.clone(),
            )
        })
        .unwrap_or_default();
    let runtime = bootstrap_plugins_v2(
        context.tools.clone(),
        context.hooks.clone(),
        context.mcp.clone(),
        context.skills.clone(),
        context.factory.clone(),
        PluginBootstrapOptions {
            workspace: context.workspace.clone(),
            session_id: context.session_id,
            model_registry: context.model_registry.clone(),
            enabled_plugins: enabled,
            disabled_plugins: cfg.plugins.disabled_plugins.clone(),
            plugin_configs: disable_plugin_smart_switch_polling(&cfg.plugins.config),
            event_tx: Some(context.event_tx.clone()),
            runtime_plugins: build_runtime_plugins(
                &cfg,
                &model,
                quota_tracker,
                owner_thread.as_deref(),
                context.memory_editor.clone(),
                preserved_prompt,
                preserved_goal,
            ),
            prompt_sections_sink: sinks.as_ref().map(|s| s.0.clone()),
            traffic_transforms_sink: sinks.as_ref().map(|s| s.1.clone()),
            extra,
        },
    )
    .await;
    register_user_commands_for(&runtime, &context.workspace).await;
    if let Err(error) = agent.inner.hook_store.apply_disabled(&context.hooks) {
        reload_plugins_v2(&runtime, empty_reload_options()).await;
        context.status.clear().await?;
        *shared.lock().await = None;
        return Err(error);
    }
    if let Some(owner) = owner_thread {
        crate::state::plugin_hooks::sync_plan_mode_gate_marker(
            &owner.hook_engine(),
            &context.hooks,
        );
    }
    *shared.lock().await = runtime.lock().await.take();
    Ok(())
}

/// 在当前已挂载会话的原地热重装 `goal-mode` 插件以恢复指定 `GoalState`（保留累积轮次与 token）。
pub(crate) async fn reload_goal_mode_plugin(
    agent: &MinimalAgent,
    state: zhuye_protocol::GoalState,
    reset_stop_counters: bool,
) -> anyhow::Result<()> {
    let timeout = crate::state::reload::PLUGIN_READY_TIMEOUT;
    if let Some(thread) = agent.current_thread()
        && let Some(reason) =
            crate::state::reload::wait_plugins_bounded(agent, &thread, timeout).await
    {
        anyhow::bail!("{reason}");
    }
    let Some(_mount) =
        crate::state::reload::acquire_mount_lock_bounded(&agent.inner.plugin_mount_lock, timeout)
            .await
    else {
        anyhow::bail!(
            "插件挂载锁未在 {} 秒内释放，无法热重装 goal-mode 插件",
            timeout.as_secs()
        );
    };
    let cfg = agent.inner.cfg.read().clone();
    let preserved_prompt = agent
        .current_thread()
        .as_deref()
        .and_then(crate::state::reload::read_smart_prompt_snapshot)
        .map(|snap| snap.selection);
    reload_plugins_v2_with_scope(
        agent,
        &cfg,
        false,
        false,
        true,
        false,
        preserved_prompt,
        Some((state, reset_stop_counters)),
    )
    .await
}
