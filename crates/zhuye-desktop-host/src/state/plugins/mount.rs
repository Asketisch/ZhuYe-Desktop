//! 会话绑定后的异步 Plugin v2 运行时挂载。

use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_core::config::M4Deps;
use zhuye_hooks::HookEngine;
use zhuye_llm::{SharedModelRegistry, SharedQuotaTracker};
use zhuye_mcp::McpConnectionManager;
use zhuye_plugin::{PluginBootstrapOptions, bootstrap_plugins_v2, reload_plugins_v2};
use zhuye_protocol::ThreadId;
use zhuye_subagent::SubAgentFactory;

use super::super::MinimalAgent;
use super::{
    PluginRuntimeContext, build_runtime_plugins, canonical_enabled, empty_reload_options,
    register_user_commands_for,
};

/// `construct_thread` 收集的挂载材料（sync 侧只收集，异步任务里真挂）。
pub struct PluginMount {
    pub sid: ThreadId,
    pub thread: Arc<AgentThread>,
    pub hook_engine: Arc<HookEngine>,
    pub bridge: Arc<super::super::plugin_hooks::PluginHookBridge>,
    pub ready: tokio::sync::watch::Sender<bool>,
    pub activation: tokio::sync::watch::Receiver<bool>,
    pub m4: M4Deps,
    pub model: String,
    pub registry: SharedModelRegistry,
    pub child_registry: Option<SharedModelRegistry>,
    pub quota_tracker: Option<SharedQuotaTracker>,
}

/// 异步挂载插件运行时，在线程发布后结束旧会话、卸旧并装新。
///
/// `PluginLoaded` 事件经 session broadcast 透传；钩子偏好无法恢复时
/// 停止挂载并拒绝提交，避免静默绕过用户的禁用设置。
pub fn spawn_mount(agent: &MinimalAgent, mount: PluginMount) {
    let status = super::super::plugin_status::PluginStatus::new(agent);
    let event_tx = status.events.clone();

    let inner = Arc::clone(&agent.inner);
    let tools = agent.inner.tools.clone();
    let mount_lock = Arc::clone(&agent.inner.plugin_mount_lock);
    let session_tx = agent.session_tx();
    let workspace = agent.workspace();
    let PluginMount {
        sid,
        thread,
        hook_engine,
        bridge,
        ready,
        mut activation,
        m4,
        model,
        registry,
        child_registry,
        quota_tracker,
    } = mount;

    agent.spawn_task(async move {
        if !*activation.borrow_and_update() {
            tokio::select! {
                result = activation.changed() => if result.is_err() || !*activation.borrow_and_update() { return; },
                _ = thread.cancel_token().cancelled() => return,
            }
        }
        let _guard = mount_lock.lock().await;
        if thread.cancel_token().is_cancelled() {
            return;
        }
        // 配置可能在排队等待期间更新，挂载前读取最新快照。
        let cfg = inner.cfg.read().clone();
        let enabled = canonical_enabled(&cfg.plugins.enabled_plugins);

        // 1. 卸旧：显式同步为空集，避免旧插件 MCP / ToolRegistry / RuntimePlugin 残留。
        let previous = inner.mounted_plugin_bridge.lock().take();
        *inner.plugin_runtime_context.lock() = None;
        if let Some(previous) = previous {
            previous.finish().await;
        }
        let old = Arc::clone(&inner.plugin_runtime);
        reload_plugins_v2(&old, empty_reload_options()).await;

        // 2. 插件专用 MCP manager（生命周期随本次挂载）。
        let (lifecycle_tx, lifecycle_rx) =
            tokio::sync::mpsc::channel::<zhuye_mcp::McpLifecycleEvent>(16);
        let mcp = Arc::new(McpConnectionManager::new(lifecycle_tx));
        crate::mcp::spawn_mcp_lifecycle_forwarder(
            lifecycle_rx,
            session_tx,
            crate::mcp::McpLifecycleDeps {
                elicitations: inner.mcp_elicitations.lock().clone(),
                tools: None,
            },
        );

        // 3. 最小 SubAgentFactory：只作插件 agents 能力挂载点。
        let factory = Arc::new(SubAgentFactory::new(
            sid,
            model.clone(),
            registry.clone(),
            child_registry,
            tools.clone(),
            thread.cancel_token().clone(),
            m4.recorder.clone(),
        ));
        factory.set_subagent_registry(m4.subagent_registry.clone());
        factory.set_parent_skills(m4.skills.clone());

        // 4. 装新并写回句柄（Plugin v2：磁盘插件 + ModelRoutingPlugin + 用户命令目录）。
        let context = PluginRuntimeContext {
            workspace: workspace.clone(),
            session_id: sid,
            model_registry: registry.clone(),
            tools,
            hooks: hook_engine.clone(),
            mcp,
            skills: m4.skills.clone(),
            factory,
            event_tx: event_tx.clone(),
            status,
            owner: Arc::downgrade(&thread),
            bridge: bridge.clone(),
        };
        let runtime = bootstrap_plugins_v2(
            context.tools.clone(),
            context.hooks.clone(),
            context.mcp.clone(),
            context.skills.clone(),
            context.factory.clone(),
            PluginBootstrapOptions {
                workspace: workspace.clone(),
                session_id: sid,
                model_registry: registry,
                enabled_plugins: enabled.clone(),
                disabled_plugins: cfg.plugins.disabled_plugins.clone(),
                plugin_configs: cfg.plugins.config.clone(),
                event_tx: Some(event_tx),
                runtime_plugins: build_runtime_plugins(
                    &cfg,
                    &model,
                    quota_tracker,
                    Some(thread.background_watch_policy()),
                ),
            },
        )
        .await;
        register_user_commands_for(&runtime, &workspace).await;
        if let Err(error) = inner.hook_store.apply_disabled(&hook_engine) {
            tracing::warn!(%error, "failed to restore hook preferences after plugin mount");
            reload_plugins_v2(&runtime, empty_reload_options()).await;
            return;
        }
        let mounted = runtime.lock().await.take();
        *inner.plugin_runtime.lock().await = mounted;
        *inner.plugin_runtime_context.lock() = Some(context);
        *inner.mounted_plugin_bridge.lock() = Some(bridge);
        ready.send_replace(true);
        tracing::debug!("[zhuye-gui] plugin runtime v2 mounted (enabled={enabled:?})");
    });
}
