//! 插件运行时接线 —— Plugin v2（磁盘插件 + `ModelRoutingPlugin` + `[plugins.config]` + 用户 commands 目录）。
//!
//! 保留既有生命周期设计：挂载与线程同寿，rebind 时显式 `reload_plugins_v2` 清空旧 runtime；
//! submit 边界通过 [`expand_submission`] 把 `/command` 展开为命令正文。

pub mod expand;
pub mod mount;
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
/// `queue`·`goal`）同步到共享 `ToolRegistry` —— 按**当前配置**即时 register/unregister。
pub fn apply_bundled_tool_gates(agent: &MinimalAgent) {
    let cfg = agent.inner.cfg.read().clone();
    apply_bundled_tool_gates_with_cfg(agent, &cfg);
}

/// 使用指定配置快照同步门控型 bundled 插件工具门。
pub fn apply_bundled_tool_gates_with_cfg(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    let mut gates = zhuye_plugin::bundled_tool_gates(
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

/// 构造当前配置与模型下的进程内 `RuntimePlugin` 列表（`ModelRoutingPlugin` 与 `BackgroundWatchPlugin`）。
pub fn build_runtime_plugins(
    cfg: &zhuye_config::ZhuyeConfig,
    model: &str,
    quota_tracker: Option<SharedQuotaTracker>,
    background_watch_policy: Option<Arc<zhuye_tools::BackgroundWatchPolicy>>,
) -> Vec<Arc<dyn RuntimePlugin>> {
    vec![
        Arc::new(zhuye_model_routing::ModelRoutingPlugin::from_zhuye_config(
            cfg,
            Some(model),
            quota_tracker,
        )),
        Arc::new(zhuye_plugin::BackgroundWatchPlugin::new(
            background_watch_policy,
            zhuye_plugin::BackgroundWatchConfig::default(),
        )),
    ]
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
}

pub(crate) fn empty_reload_options() -> PluginReloadOptions {
    PluginReloadOptions {
        enabled_plugins: Vec::new(),
        disabled_plugins: Vec::new(),
        plugin_configs: std::collections::HashMap::new(),
        updated_runtime_plugins: Vec::new(),
    }
}

/// 兼容旧入口：使用 `enabled` 与当前 `agent` 配置全量同步 Plugin v2。
/// 调用方持有 `plugin_mount_lock`。
pub async fn reload_enabled_plugins(
    agent: &MinimalAgent,
    enabled: &[String],
) -> anyhow::Result<()> {
    let mut cfg = agent.inner.cfg.read().clone();
    cfg.plugins.enabled_plugins = enabled.to_vec();
    reload_plugins_v2_for_config(agent, &cfg).await
}

/// 按给定配置全量同步磁盘插件、`disabled_plugins`、`[plugins.config]` 与 `ModelRoutingPlugin`。
/// 调用方持有 `plugin_mount_lock`。
pub async fn reload_plugins_v2_for_config(
    agent: &MinimalAgent,
    cfg: &zhuye_config::ZhuyeConfig,
) -> anyhow::Result<()> {
    let enabled = canonical_enabled(&cfg.plugins.enabled_plugins);
    let context = agent.inner.plugin_runtime_context.lock().clone();
    let Some(context) = context else {
        return Ok(());
    };
    let _gate = context.bridge.reload_gate.write().await;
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
    let bg_policy = agent
        .inner
        .thread
        .lock()
        .as_ref()
        .map(|t| t.background_watch_policy());
    let updated_runtime_plugins = build_runtime_plugins(cfg, &model, quota_tracker, bg_policy);
    reload_plugins_v2(
        &shared,
        PluginReloadOptions {
            enabled_plugins: enabled,
            disabled_plugins: cfg.plugins.disabled_plugins.clone(),
            plugin_configs: cfg.plugins.config.clone(),
            updated_runtime_plugins,
        },
    )
    .await;
    register_user_commands_for(&shared, &context.workspace).await;
    if let Err(error) = agent.inner.hook_store.apply_disabled(&context.hooks) {
        reload_plugins_v2(&shared, empty_reload_options()).await;
        context.status.clear().await?;
        return Err(error);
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
    let bg_policy = agent
        .inner
        .thread
        .lock()
        .as_ref()
        .map(|t| t.background_watch_policy());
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
            plugin_configs: cfg.plugins.config.clone(),
            event_tx: Some(context.event_tx.clone()),
            runtime_plugins: build_runtime_plugins(&cfg, &model, quota_tracker, bg_policy),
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
    *shared.lock().await = runtime.lock().await.take();
    Ok(())
}
