//! 会话绑定后的异步 Plugin v2 运行时挂载。

use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_core::config::M4Deps;
use zhuye_hooks::HookEngine;
use zhuye_llm::{SharedModelRegistry, SharedQuotaTracker};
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
    pub memory_editor: Option<Arc<dyn zhuye_memory::storage::editor::MemoryEditor>>,
    pub model: String,
    pub registry: SharedModelRegistry,
    pub child_registry: Option<SharedModelRegistry>,
    pub quota_tracker: Option<SharedQuotaTracker>,
    /// 启动/恢复期显式注入给 `SmartPromptPlugin` 的初始提示词选择策略。
    pub initial_prompt_selection: Option<zhuye_protocol::PromptSelection>,
    /// 启动/重绑期需保留或恢复的 `GoalState` 与是否重置阻塞计数基准。
    pub initial_goal_state: Option<(zhuye_protocol::GoalState, bool)>,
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
    let session_tx = agent.global_event_tx();
    let workspace = agent.workspace();
    let PluginMount {
        sid,
        thread,
        hook_engine,
        bridge,
        ready,
        mut activation,
        m4,
        memory_editor,
        model,
        registry,
        child_registry,
        quota_tracker,
        initial_prompt_selection,
        initial_goal_state,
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

        // 2. 插件专用 MCP manager（生命周期随本次挂载，启用 runtime_sync 完成工具对账/遥测/Elicitation）。
        let mcp = crate::mcp::new_plugin_mcp_manager(
            tools.clone(),
            inner.mcp_elicitations.lock().clone(),
            session_tx,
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
        // 装配补全(上游 `zhuye_session::configure_plugin_subagents` 同口径):
        // 此前只挂 registry + skills —— 声明 agents 的插件 spawn 时无父配置
        // (角色提示词退化为 embedded 库)、无 coordinator、子会话无 rollout
        // 血缘、不进运行注册表(`Op::Interrupt { child_id }` 定向取消不到)、
        // 模型调用不落 model-io。
        let parent_cfg = thread.config().clone();
        factory.set_workspace(workspace.clone());
        factory.set_parent_config(parent_cfg.clone());
        if m4.recorder.is_some() {
            factory.set_rollout_base(zhuye_rollout::path::default_base());
        }
        if let Some(runtime) = parent_cfg.subagent_runtime.clone() {
            factory.set_runtime_registry(runtime);
        }
        if let Some(telemetry) = parent_cfg.telemetry.clone() {
            factory.set_telemetry(Some(telemetry));
        }
        zhuye_session::apply_coordinator_from_config(&cfg, &workspace, Some(&m4), &factory, &tools);
        // 已知限制:插件工厂的 ApprovalContext 是独立默认实例(上游库门面与
        // 主会话共用同一工厂,桌面插件工厂是分立件;上游 SubAgentFactory 无
        // setter)。插件子代理的审批回执路由共享表待上游补
        // `set_approval_context` 后接入。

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
            memory_editor: memory_editor.clone(),
        };
        let (prompt_sections_sink, traffic_transforms_sink) =
            zhuye_session::thread_plugin_sinks(&thread);
        let extra = zhuye_session::thread_runtime_plugin_extras_with_selection(
            &thread,
            &cfg,
            initial_prompt_selection.clone(),
        );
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
                plugin_configs: super::disable_plugin_smart_switch_polling(&cfg.plugins.config),
                event_tx: Some(event_tx),
                runtime_plugins: build_runtime_plugins(
                    &cfg,
                    &model,
                    quota_tracker,
                    Some(&thread),
                    memory_editor,
                    initial_prompt_selection,
                    initial_goal_state,
                ),
                prompt_sections_sink: Some(prompt_sections_sink),
                traffic_transforms_sink: Some(traffic_transforms_sink),
                extra,
            },
        )
        .await;
        register_user_commands_for(&runtime, &workspace).await;
        // 若控制面曾登记纯内存内联命令，重挂后按命名空间幂等恢复。
        let inline_snapshot: Vec<(String, Vec<zhuye_plugin::LoadedCommand>)> = inner
            .inline_commands
            .lock()
            .iter()
            .map(|(ns, cmds)| (ns.clone(), cmds.clone()))
            .collect();
        if !inline_snapshot.is_empty()
            && let Some(rt) = runtime.lock().await.as_ref()
        {
            for (ns, cmds) in inline_snapshot {
                rt.commands_registry().add_plugin(&ns, cmds);
            }
        }
        if let Err(error) = inner.hook_store.apply_disabled(&hook_engine) {
            tracing::warn!(%error, "failed to restore hook preferences after plugin mount");
            reload_plugins_v2(&runtime, empty_reload_options()).await;
            return;
        }
        crate::state::plugin_hooks::sync_plan_mode_gate_marker(
            &thread.hook_engine(),
            &hook_engine,
        );
        let mounted = runtime.lock().await.take();
        *inner.plugin_runtime.lock().await = mounted;
        *inner.plugin_runtime_context.lock() = Some(context);
        *inner.mounted_plugin_bridge.lock() = Some(bridge);
        ready.send_replace(true);
        if inner
            .sessions
            .current_thread()
            .is_some_and(|cur| Arc::ptr_eq(&cur, &thread))
        {
            crate::state::reload::clear_plugin_wait_timeout(&inner);
        }
        tracing::debug!("[zhuye-gui] plugin runtime v2 mounted (enabled={enabled:?})");
    });
}
