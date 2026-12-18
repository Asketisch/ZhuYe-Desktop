//! construct 子域。

pub(crate) mod exec_tools;
pub(crate) mod hosted;
pub(crate) mod install;
pub(crate) mod memory_consolidation;
pub(crate) mod model_spec;
pub(crate) mod session_deps;
pub(crate) mod thread_factory;

/// 为新构造的线程挂接首轮上下文注入钩子（`AGENTS.md` / 环境块 / 门控跨会话笔记召回）。
pub(super) fn register_context_hooks(
    hook_engine: &zhuye_hooks::HookEngine,
    cfg_snapshot: &zhuye_config::ZhuyeConfig,
    workspace: &std::path::Path,
    recall_sid: &str,
    agents_md_max_bytes: Option<usize>,
) {
    if cfg_snapshot.active.agents_md.unwrap_or(true) {
        let user_data_dir = zhuye_config::data_path_or_relative(&[]);
        hook_engine.register(crate::domain::prompt_env::AgentsMdHook::new(
            workspace.to_path_buf(),
            Some(user_data_dir),
            agents_md_max_bytes,
        ));
    }
    hook_engine.register(crate::domain::prompt_env::EnvContextHook::new(
        workspace.to_path_buf(),
    ));
    // 修复原因：与上游 `zhuye_session::register_context_injection_hooks` 同源受 `notes-recall`
    // 门控控制，避免 `disabled_plugins` 显式关闭或 `Pure` 档位下仍静默注入跨会话笔记。
    if zhuye_plugin::bundled_plugin_enabled_with_profile(
        "notes-recall",
        cfg_snapshot.plugins.profile,
        &cfg_snapshot.plugins.enabled_plugins,
        &cfg_snapshot.plugins.disabled_plugins,
    ) {
        let mut recall_hook =
            crate::domain::recall_hook::CrossSessionRecallHook::new(recall_sid.to_string());
        if zhuye_memory::backend_from_env() == zhuye_memory::MemoryBackend::Sqlite {
            recall_hook = recall_hook.with_workspace_filter(workspace.display().to_string());
        }
        hook_engine.register(recall_hook);
    }
}
