//! 独立托管会话 `AgentThread` 构造器（专为 Tailscale P2P 远端工作区请求服务）。
//!
//! 与 [`super::thread_factory::construct_thread_with_restore`] 共享配置映射、Hook、
//! M4 依赖及脱敏口径，但**完全隔离**于本机 GUI 前台：
//! - 使用独立的 `ToolRegistry`，绝不写入或清空 `agent.inner.plugin_hook_slot`；
//! - 显式绑定传入的 `workspace` 根目录，绝不修改 `agent.workspace()`；
//! - 未调用 `install_agent_thread`（如单测轻量环境）时安全回退空 `ModelRegistry`，避免 panic。

use std::path::PathBuf;
use std::sync::Arc;

use zhuye_core::{AgentConfig, AgentThread};
use zhuye_llm::{ChatMessage, ModelRegistry};
use zhuye_protocol::{PermissionMode, ThreadId};
use zhuye_tools::ToolRegistry;

use super::install::{builtin_tool_registration_inputs, register_builtin_tools};
use super::session_deps::{
    bootstrap_session_m4, build_side_channel_driver, build_telemetry_sink,
};
use crate::state::MinimalAgent;
use crate::state::sandbox_writable::merged_sandbox_writable;

/// 为同账户远端节点按显式 `workspace` 与 `sid` 构造独立 `AgentThread`。
pub(crate) fn construct_hosted_thread(
    agent: &MinimalAgent,
    workspace: PathBuf,
    sid: ThreadId,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
) -> anyhow::Result<Arc<AgentThread>> {
    let cfg_snapshot = agent.inner.cfg.read().clone();
    let model_spec = agent.inner.model_spec.read().clone();
    let registry = agent
        .inner
        .model_registry
        .lock()
        .clone()
        .unwrap_or_else(|| Arc::new(ModelRegistry::new()));

    // 独立工具注册表，避免并发远端请求干扰本地 GUI 前台技能 / 记忆工具视图。
    let tools = Arc::new(ToolRegistry::new());
    let (max_questions, max_options, gates) = builtin_tool_registration_inputs(&cfg_snapshot);
    register_builtin_tools(&tools, max_questions, max_options, gates);
    crate::state::subagents::register_task_tools(&tools, agent.task_manager());
    crate::browser_backend::agent_tools::register_native_browser_tools(&tools, agent);

    let sanitizer = zhuye_session::build_sanitizer(cfg_snapshot.sanitize.as_ref());
    let (prompt_guard, guard_stats) = crate::state::prompt_guard::sync(agent, &cfg_snapshot);
    let policy = Arc::new(cfg_snapshot.routing_policy_with(&model_spec));
    let effort_model_routes = cfg_snapshot.effort_model_routes();
    let mut tool_env = crate::state::web_search::tool_env(&cfg_snapshot);
    crate::shell_env::inject_effective_path(&mut tool_env);

    let mut hooks_cfg = zhuye_hooks::config::HooksConfig::from_zhuye_section(&cfg_snapshot.hooks);
    if hooks_cfg.enabled.is_none() {
        hooks_cfg.enabled = Some(Vec::new());
    }
    let hook_engine = Arc::new(hooks_cfg.build_engine());
    let rbe_section = cfg_snapshot.hooks.read_before_edit.as_ref();
    let (_rbe_state, rbe_hook) = zhuye_hooks::builtins::build_read_before_edit(
        rbe_section.and_then(|s| s.enabled),
        rbe_section.and_then(|s| s.mtime_drift_tolerance_ms),
    );
    hook_engine.register(rbe_hook);
    let _ = agent.inner.hook_store.apply_disabled(&hook_engine);

    if cfg_snapshot.active.agents_md.unwrap_or(true) {
        let user_data_dir = zhuye_config::data_path_or_relative(&[]);
        hook_engine.register(crate::domain::prompt_env::AgentsMdHook::new(
            workspace.clone(),
            Some(user_data_dir),
            agent.agents_md_max_bytes(),
        ));
    }
    hook_engine.register(crate::domain::prompt_env::EnvContextHook::new(
        workspace.clone(),
    ));
    let mut recall_hook = crate::domain::recall_hook::CrossSessionRecallHook::new(sid.to_string());
    if zhuye_memory::backend_from_env() == zhuye_memory::MemoryBackend::Sqlite {
        recall_hook = recall_hook.with_workspace_filter(workspace.display().to_string());
    }
    hook_engine.register(recall_hook);

    let mut cfg = AgentConfig::new(model_spec.clone(), workspace.clone())
        .with_approvals(true)
        .with_policy(policy)
        .with_effort_model_routes(effort_model_routes)
        .with_max_iterations(zhuye_core::config::max_iterations_from_env(
            cfg_snapshot.active.max_iterations,
        ))
        .with_sandbox_default(Some(crate::state::sandbox::effective_os_sandbox_enabled(
            cfg_snapshot.sandbox.os_level.unwrap_or(true),
        )))
        .with_approval_policy(agent.effective_pinned_approval_policy(Some(sid)))
        .with_token_budget(zhuye_core::config::token_budget_from_env(
            cfg_snapshot
                .token_budget
                .as_ref()
                .and_then(|section| section.session_total_tokens),
        ))
        .with_quota_tracker(agent.inner.quota_tracker.lock().clone())
        .with_sandbox_writable(merged_sandbox_writable(
            cfg_snapshot.sandbox.writable_dirs.clone(),
            Vec::new(),
        ))
        .with_sandbox_network(Some(cfg_snapshot.sandbox.allow_network))
        .with_sandbox_network_allowlist(
            cfg_snapshot.sandbox.network_allowlist.clone(),
            cfg_snapshot.sandbox.strict_network,
        )
        .with_sandbox_protect_git(cfg_snapshot.sandbox.protect_git)
        .with_initial_effort(cfg_snapshot.resolve_reasoning_effort())
        .with_context_window_overrides(cfg_snapshot.effective_context_window_overrides(&model_spec))
        .with_tool_env(tool_env.clone())
        .with_session_id(sid);

    let telemetry_sink = build_telemetry_sink(&cfg_snapshot, Some(sid));
    cfg = cfg.with_telemetry(telemetry_sink.clone());
    cfg.prompt_guard = prompt_guard.clone();
    cfg.guard_stats = guard_stats.clone();
    cfg = crate::state::permissions::apply_permission_layers(cfg, &cfg_snapshot, &workspace);

    // 仅在非内存隔离态挂接磁盘 rollout recorder，避免单测污染真实用户目录。
    if !agent.inner.host_workspace.is_isolated() {
        let audit_dir = zhuye_config::data_path_or_relative(&[]);
        let audit_log = zhuye_session::open_session_audit_log(Some(&audit_dir));
        cfg = cfg.with_audit_log(Some(audit_log));
        let active_agent = agent.active_agent();
        let (m4_out, compact_prefix_slot) = bootstrap_session_m4(
            &workspace,
            &active_agent,
            &cfg.current_model(),
            &registry,
            sid,
            &cfg_snapshot,
            telemetry_sink.clone(),
        );
        super::exec_tools::register_memory_tools(&tools, &m4_out, &active_agent, sid);
        let mut m4 = m4_out.deps;
        tools.register_runtime_tool(Arc::new(zhuye_skills::LoadSkillTool::new(
            m4.skills.clone(),
        )));
        tools.register_runtime_tool(Arc::new(zhuye_skills::ReadSkillResourceTool::new(
            m4.skills.clone(),
        )));
        m4.recorder = Some(Arc::new(
            crate::state::session_coordinator::recorder_guard::GuardedRecorder::new(
                zhuye_rollout::JsonlRolloutWriter::new(zhuye_rollout::path::default_base(), sid),
                agent.sessions().gate_for(sid),
            ),
        ));
        crate::state::subagents::expose_task_tools(&m4, agent.task_manager());
        cfg = cfg
            .with_m4(m4)
            .with_compact_main_prefix_slot(compact_prefix_slot);
    }

    if !preload.is_empty() {
        cfg = cfg.with_preload_messages(preload);
    }
    if let Some(mode) = initial_mode {
        cfg = cfg.with_initial_permission_mode(mode);
    }
    let side_driver = build_side_channel_driver(
        agent,
        &cfg,
        &cfg_snapshot,
        registry.clone(),
        telemetry_sink,
        (prompt_guard, guard_stats),
        tool_env,
    );
    cfg = cfg.with_side_channel_driver(side_driver);

    Ok(Arc::new(AgentThread::new(
        cfg,
        registry,
        tools,
        Some(sanitizer),
        Some(hook_engine),
    )))
}
