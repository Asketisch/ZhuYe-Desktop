//! 模型接入栈热重载 —— coding plan 切换的"立即生效"闭环。
//!
//! 背景:`zhuye_save_config` 长期以来只热更新共享 cfg,**不**重建
//! `ModelRegistry`(memoized 于 `inner.model_registry`)。用户在设置里
//! 添加/切换 coding plan(模型组凭据池 / `[active].group`)后必须重启
//! 应用才生效 —— 对"额度耗尽自动切换备用计划"的体验是致命断点。
//!
//! 本模块在保存配置后:
//! 1. 用上游 `ZhuyeConfig::diff` 取强类型配置差异,判定模型接入栈
//!    (`provider_stack_changed`)或线程构造期快照的段(`thread_config_changed`)
//!    是否变化;无关段(显示、MCP…)变更不打扰运行中的会话。例外:
//!    `[plugins]` 段变更走轻量 diff 同步(挂/卸插件,不动线程,见
//!    `hot_reload_provider_stack` 步骤 0),`[web_search]` 变更先差量同步
//!    工具门(按 API key 有无注册 / 反注册 `web_search`)。
//! 2. 模型接入栈变化时，对齐同类桌面客户端采用**原地热切换**：
//!    在共享 `Arc<ModelRegistry>` 上执行 `apply_to_registry`（新模型解析失败即回滚），
//!    同步 `model_spec`、上下文窗口覆盖、压缩阈值、`QuotaTracker` 与前后台线程配置，
//!    不取消在途回合、不清空后台线程，新模型与预算在下一次请求/下一回合生效。
//! 3. 仅当 hooks 或线程构造期快照段（沙箱、权限、脱敏、coordinator 等）变化且当前有绑定会话时，
//!    replay 历史后 `rebind_session_forced`（仅清理空闲旧快照后台线程，保留活跃后台会话）。
//!
//! 整个重载在调用方的配置写锁与会话切换锁之下执行,因此对插件挂载就绪的
//! 等待必须带上限(`PLUGIN_READY_TIMEOUT`):挂载可能卡死在别处,无上限的
//! 等待会把之后的配置事务、Op 提交(思考强度 / 权限 / 审批)与会话切换
//! 一并无声挂死。

use tracing::{info, warn};

use zhuye_config::{ConfigDiff, ConfigSection, ZhuyeConfig};

use super::MinimalAgent;
use super::session_coordinator::BackgroundHotSwitchParams;
use goal::{capture_goal_reload_snapshot, sync_restored_goal_after_reload};
pub(crate) use plugin_wait::{
    PLUGIN_READY_TIMEOUT, acquire_mount_lock_bounded, clear_plugin_wait_timeout,
    wait_plugins_bounded,
};
pub(crate) use smart_prompt::read_smart_prompt_snapshot;
use smart_prompt::{capture_prompt_reload_snapshot, maybe_switch_auto_prompt_after_model_change};

/// 判定 `active` 段是否仅变更了 `max_iterations`（支持原地热更新，无需重建模型注册表或打断当前会话）。
fn active_only_max_iterations_changed(old: &ZhuyeConfig, new: &ZhuyeConfig) -> bool {
    if old.active.max_iterations == new.active.max_iterations {
        return false;
    }
    let mut normalized = new.active.clone();
    normalized.max_iterations = old.active.max_iterations;
    normalized == old.active
}

/// 模型接入栈是否变化(决定是否重建 `ModelRegistry` 并打断当前线程)。
///
/// 词表与差异判定由上游 `ZhuyeConfig::diff` 提供 —— 强类型穷尽解构,上游
/// 新增顶层配置段时必须在 `ConfigSection` 显式归类,漏报在编译期暴露(手抄
/// 字段比对曾漏掉 `model` / `context_windows`,改窗口覆盖要等下次切会话才
/// 生效)。口径 = 上游 `affects_model_registry`(`model_group` / `active` /
/// `model` / `context_windows` / `model_discovery`)+ `routing`(路由策略与
/// effort 路由随线程一起重建)；例外：仅调整 `active.max_iterations` 时就地更新，不打断会话。
fn provider_stack_changed(diff: &ConfigDiff, old: &ZhuyeConfig, new: &ZhuyeConfig) -> bool {
    if diff.any(&[
        ConfigSection::ModelGroup,
        ConfigSection::Model,
        ConfigSection::ContextWindows,
        ConfigSection::ModelDiscovery,
        ConfigSection::Routing,
    ]) {
        return true;
    }
    diff.contains(ConfigSection::Active) && !active_only_max_iterations_changed(old, new)
}

/// 线程构造期快照的配置段是否变化(变化 → 强制重绑当前会话)。
///
/// 桌面的热重载是「重建线程」而非上游的原地更新:凡 `construct_thread` 在
/// 构造期读取的段都在此列出,不列则改配置要等下次切会话才生效 ——
/// 沙箱、治理参数、脱敏、压缩、提示词默认方案、子代理模型与 spec、
/// coordinator、web_search key、权限规则与 telemetry 均随重绑对当前会话
/// 生效。`active.agents_md` 已随 `active` 段计入接入栈;门控标志
/// (`verify-hooks` / `tool-defer` / `notes-recall`)由 `plugins` 段派生。
fn thread_snapshot_changed(diff: &ConfigDiff, old: &ZhuyeConfig, new: &ZhuyeConfig) -> bool {
    if diff.any(&[
        ConfigSection::Compact,
        ConfigSection::TaskBudget,
        ConfigSection::Sandbox,
        ConfigSection::Sanitize,
        ConfigSection::PromptGuard,
        ConfigSection::Provenance,
        ConfigSection::DynamicContext,
        ConfigSection::Prompts,
        ConfigSection::SubagentModels,
        ConfigSection::Subagents,
        ConfigSection::Coordinator,
        ConfigSection::WebSearch,
        ConfigSection::Permissions,
        ConfigSection::ToolResults,
        ConfigSection::ToolJournal,
        ConfigSection::TurnScheduling,
        ConfigSection::Telemetry,
    ]) {
        return true;
    }
    let gates = |cfg: &ZhuyeConfig| {
        zhuye_plugin::bundled_tool_gates_with_profile(
            cfg.plugins.profile,
            &cfg.plugins.enabled_plugins,
            &cfg.plugins.disabled_plugins,
        )
    };
    let gate_enabled = |name: &str, cfg: &ZhuyeConfig| {
        zhuye_plugin::bundled_plugin_enabled_with_profile(
            name,
            cfg.plugins.profile,
            &cfg.plugins.enabled_plugins,
            &cfg.plugins.disabled_plugins,
        )
    };
    gates(old).tool_defer != gates(new).tool_defer
        || gate_enabled("verify-hooks", old) != gate_enabled("verify-hooks", new)
        || gate_enabled("notes-recall", old) != gate_enabled("notes-recall", new)
}

/// 保存配置后的模型接入栈热重载(见模块文档)。
///
/// 必须在 tokio 上下文调用(replay 是 async;`rebind_session_forced` 内部
/// `AgentThread::new` 会 `tokio::spawn`)。失败只记日志、不回滚配置 ——
/// 配置本身已合法写盘,下次 rebind/install 自然生效。
///
/// 返回模型解析、会话回放或重绑失败的原因；配置已写盘，错误同步到
/// `agent_status.degraded_reason`，调用方可据此提示用户。
///
/// 返回类型擦除的 boxed future 而非 `async fn`:上层配置保存服务会把每层
/// future 的具体类型逐层内联,`Send` 自动推导深度已贴近 rustc 递归上限
/// (多内联一层即 `E0275`);擦除后上层类型深度不再随本函数内部实现增长。
pub(crate) fn hot_reload_provider_stack<'a>(
    agent: &'a MinimalAgent,
    old: &'a zhuye_config::ZhuyeConfig,
    new: &'a zhuye_config::ZhuyeConfig,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<String>> + Send + 'a>> {
    Box::pin(hot_reload_provider_stack_bounded(
        agent,
        old,
        new,
        PLUGIN_READY_TIMEOUT,
    ))
}

/// [`hot_reload_provider_stack`] 的可注入就绪等待上限版本(单测用短上限复现挂载卡死)。
async fn hot_reload_provider_stack_bounded(
    agent: &MinimalAgent,
    old: &zhuye_config::ZhuyeConfig,
    new: &zhuye_config::ZhuyeConfig,
    plugin_ready_timeout: std::time::Duration,
) -> Option<String> {
    // 调用方持有配置写锁；会话切换也遵循配置锁 → 会话锁的顺序。
    let _transition = agent.lock_session_transition().await;
    let mut reload_errors = Vec::new();
    let old_model_spec = agent.model_spec();
    if let Some(thread) = agent.current_thread()
        && let Some(reason) = wait_plugins_bounded(agent, &thread, plugin_ready_timeout).await
    {
        // 旧线程插件未就绪只影响提示词 / 目标快照的读取(按未挂载处理),不阻断重载。
        warn!(
            "[zhuye-gui] {reason} on the previous thread; proceeding without its plugin snapshot"
        );
    }
    let prev_prompt_snapshot = capture_prompt_reload_snapshot(agent, old, &old_model_spec);
    let prev_goal_snapshot = capture_goal_reload_snapshot(agent);
    let current_thread = agent.current_thread();
    let budget_update = (old.token_budget != new.token_budget).then(|| {
        zhuye_core::config::token_budget_from_env(
            new.token_budget
                .as_ref()
                .and_then(|section| section.session_total_tokens),
        )
    });
    let warming_update = (old.cache_warming != new.cache_warming).then(|| {
        new.cache_warming
            .as_ref()
            .map_or_else(zhuye_llm::CacheWarmingSettings::default, |s| s.resolved())
    });
    let max_iter_update = (old.active.max_iterations != new.active.max_iterations)
        .then(|| zhuye_core::config::max_iterations_from_env(new.active.max_iterations));
    if let Some(thread) = current_thread.as_ref() {
        if let Some(budget) = budget_update {
            thread.config().set_token_budget(budget);
        }
        if let Some(settings) = warming_update.clone() {
            thread.config().enable_cache_warming(settings);
        }
        if let Some(limit) = max_iter_update {
            thread.config().set_max_iterations(limit);
        }
    }
    if budget_update.is_some() || warming_update.is_some() || max_iter_update.is_some() {
        agent.sessions().sync_background_runtime_tuning(
            budget_update,
            warming_update,
            max_iter_update,
        );
    }
    if old != new
        && let Some(thread) = current_thread.as_ref()
    {
        thread.config().bump_cache_generation();
    }
    let diff = old.diff(new);
    // 0. 插件/路由/提示词/目标/脱敏段变更：不打断会话直接 diff 同步 Plugin v2。
    let routing_changed = diff.contains(ConfigSection::Routing);
    let prompts_changed = diff.contains(ConfigSection::Prompts);
    let goal_changed = diff.contains(ConfigSection::Goal);
    let sanitize_changed = diff.contains(ConfigSection::Sanitize);
    let plugins_changed = diff.any(&[
        ConfigSection::Plugins,
        ConfigSection::Routing,
        ConfigSection::Prompts,
        ConfigSection::Goal,
        ConfigSection::Sanitize,
    ]) || agent.inner.pending_plugin_reload_error.lock().is_some();
    if plugins_changed {
        info!(
            "[zhuye-gui] plugins/routing/prompts/goal/sanitize section changed; syncing Plugin v2 runtime: {:?}",
            new.plugins.enabled_plugins
        );
        crate::state::plugins::apply_bundled_tool_gates_with_cfg(agent, new);
        if let Some(_mount) =
            acquire_mount_lock_bounded(&agent.inner.plugin_mount_lock, plugin_ready_timeout).await
        {
            let preserved = prev_prompt_snapshot
                .as_ref()
                .and_then(|s| s.override_sel.clone());
            match Box::pin(super::plugins::reload_plugins_v2_with_scope_bounded(
                agent,
                new,
                routing_changed,
                prompts_changed,
                goal_changed,
                sanitize_changed,
                preserved,
                goal_changed.then(|| prev_goal_snapshot.clone()).flatten(),
                plugin_ready_timeout,
            ))
            .await
            {
                Ok(()) => clear_pending_plugin_reload(agent),
                Err(error) => {
                    let message = format!("plugin runtime reload failed: {error:#}");
                    warn!("[zhuye-gui] {message}; continuing other configuration updates");
                    *agent.inner.pending_plugin_reload_error.lock() = Some(message.clone());
                    reload_errors.push(message);
                }
            }
        } else {
            let message = format!(
                "插件挂载锁未在 {} 秒内释放，已跳过本次插件运行时重载",
                plugin_ready_timeout.as_secs()
            );
            warn!("[zhuye-gui] {message}; continuing other configuration updates");
            *agent.inner.pending_plugin_reload_error.lock() = Some(message.clone());
            reload_errors.push(message);
        }
    } else if diff.contains(ConfigSection::WebSearch) {
        // `web_search` 工具门按 API key 有无差量注册 / 反注册（与上面同一
        // 同步入口）。此前只在 plugins / routing 变更时才走到这里：填了
        // key 工具也不进注册表，要重启才生效。
        crate::state::plugins::apply_bundled_tool_gates_with_cfg(agent, new);
    }
    let only_max_iter_changed = active_only_max_iterations_changed(old, new);
    let provider_changed = provider_stack_changed(&diff, old, new)
        || agent.inner.pending_model_discovery_error.lock().is_some();
    if diff.contains(ConfigSection::PromptGuard) {
        super::prompt_guard::sync(agent, new);
    }
    if diff.contains(ConfigSection::Sandbox) {
        agent.browser_actuator().sync_policy(new).await;
    }
    // `[ask_user_question].max_questions` 在工具注册期定型:重注册内置工具
    // 面即热生效(共享 registry 按名查找,无需重绑会话)。此前不在任何重载
    // 词表里 —— 改该配置要重启应用才生效。
    if diff.contains(ConfigSection::AskUserQuestion) {
        super::install::resync_builtin_tools_on_config_reload(agent);
    }
    if diff.contains(ConfigSection::McpServers)
        && let Err(err) = crate::mcp::reload_user_mcp(agent, new).await
    {
        reload_errors.push(err);
    }
    if diff.contains(ConfigSection::LspServers) {
        crate::lsp_runtime::reload_lsp(agent, old, new).await;
    }
    // 线程构造期快照的段（沙箱、治理参数、门控标志等）变更后重绑才能生效。
    let thread_config_changed = thread_snapshot_changed(&diff, old, new);
    if thread_config_changed {
        info!("[zhuye-gui] thread configuration changed; forcing rebind");
    }
    if !provider_changed
        && !thread_config_changed
        && old.hooks == new.hooks
        && agent.inner.pending_rebind_error.lock().is_none()
    {
        return finish_reload(agent, old, new, reload_errors);
    }
    if provider_changed {
        info!(
            "[zhuye-gui] model group stack changed; hot-swapping shared registry + quota tracker in place"
        );

        // 1. 在前后台线程共享的 Arc<ModelRegistry> 上原地更新凭据池（解析失败即回滚旧配置），
        //    避免为切换模型/模型组取消在途回合或清空后台会话线程。
        zhuye_config::model_discovery::clear_catalog_cache();
        let existing_registry = agent.inner.model_registry.lock().clone();
        let (registry, mut applied_in_place) = match existing_registry {
            Some(reg) => (reg, false),
            None => {
                let reg = super::thread_factory::build_registry(new);
                *agent.inner.model_registry.lock() = Some(reg.clone());
                (reg, false)
            }
        };
        let mut apply_err = None;
        if let Err(err) = new.apply_to_registry(&registry) {
            warn!("[zhuye-gui] apply_to_registry failed ({err}); keeping previous registry state");
            apply_err = Some(format!("apply_to_registry failed: {err}"));
        } else {
            applied_in_place = true;
        }

        if let Some(error) = apply_err {
            *agent.inner.degraded_reason.lock() = Some(error.clone());
            *agent.inner.pending_model_discovery_error.lock() = Some(error.clone());
            reload_errors.push(error);
        } else {
            // 动态模型（如 model = "free"）解析失败 → 回滚共享 registry 并保留旧 model_spec。
            let (resolved_spec, resolve_error) =
                super::model_spec::resolve_model_spec_with_discovery(new, &registry).await;
            if let Some(ref err) = resolve_error {
                if applied_in_place && let Err(rb_err) = old.apply_to_registry(&registry) {
                    warn!("[zhuye-gui] rollback apply_to_registry failed: {rb_err}");
                }
                warn!(
                    "[zhuye-gui] model spec resolution failed ({err}); keeping previous model spec"
                );
                *agent.inner.degraded_reason.lock() = Some(err.clone());
                *agent.inner.pending_model_discovery_error.lock() = Some(err.clone());
            } else {
                super::quota::install_quota_tracker(agent, new);
                agent.inner.pending_model_discovery_error.lock().take();
                let model_spec = resolved_spec.unwrap_or_else(|| "stub/test".to_string());
                super::model_spec::sync_context_window_overrides(new, &model_spec);
                *agent.inner.model_spec.write() = model_spec.clone();
                *agent.inner.degraded_reason.lock() =
                    super::model_spec::compute_degraded_reason(new);

                let cw_overrides = new.effective_context_window_overrides(&model_spec);
                let policy = std::sync::Arc::new(new.routing_policy_with(&model_spec));
                let effort_model_routes = new.effort_model_routes();
                let trigger_policy = zhuye_core::config::compact_trigger_policy(
                    new.compact.trigger_tokens,
                    new.compact.trigger_ratio,
                );
                if let Some(thread) = agent.current_thread() {
                    let cfg = thread.config();
                    cfg.set_model(model_spec.clone());
                    cfg.set_context_window_overrides(cw_overrides.clone());
                    if routing_changed {
                        cfg.set_policy(std::sync::Arc::clone(&policy));
                        cfg.set_effort_model_routes(effort_model_routes.clone());
                    }
                    if let Some(m4) = cfg.m4.as_ref() {
                        // TriggerPolicy 为 Copy 类型，克隆无意义（clippy::clone_on_copy 拒绝）。
                        m4.compactor.set_trigger_policy(trigger_policy);
                    }
                    if diff.contains(ConfigSection::Model)
                        && agent
                            .effective_pinned_effort(agent.bound_session_id())
                            .is_none()
                        && let Some(effort) = new.resolve_reasoning_effort()
                    {
                        cfg.set_effort(effort);
                    }
                    cfg.bump_cache_generation();
                }
                agent
                    .sessions()
                    .sync_background_model_hot_switch(&BackgroundHotSwitchParams {
                        model_spec: &model_spec,
                        context_window_overrides: &cw_overrides,
                        policy: &policy,
                        effort_model_routes: &effort_model_routes,
                        compact_trigger_tokens: new.compact.trigger_tokens,
                        compact_trigger_ratio: new.compact.trigger_ratio,
                        sync_routing: routing_changed,
                    });
            }
            if let Some(error) = resolve_error {
                reload_errors.push(error);
            }
        }
    }
    if provider_changed
        || old.plugins.enabled_plugins != new.plugins.enabled_plugins
        || old.plugins.disabled_plugins != new.plugins.disabled_plugins
        || (old.active != new.active && !only_max_iter_changed)
    {
        super::quota::smart_switch::sync_smart_switch_with_cfg(agent, new);
    }

    // 动态模型尚未解析时保留现有线程；后续同一配置可重试发现。
    if agent.inner.pending_model_discovery_error.lock().is_some() {
        return finish_reload(agent, old, new, reload_errors);
    }

    let new_model_spec = agent.model_spec();
    let model_changed = old_model_spec != new_model_spec;

    // 仅模型/组/路由/凭据/发现规则变化（不涉及线程快照段或 hooks）：
    // 原地热切换已完成，绝不中断在途回合或清空后台线程。
    if !thread_config_changed
        && old.hooks == new.hooks
        && agent.inner.pending_rebind_error.lock().is_none()
    {
        if let Some(thread) = agent.current_thread()
            && model_changed
        {
            maybe_switch_auto_prompt_after_model_change(
                agent,
                &thread,
                new,
                &new_model_spec,
                prev_prompt_snapshot.as_ref(),
            );
        }
        info!(
            "[zhuye-gui] in-place model/provider hot switch completed (old={old_model_spec}, new={new_model_spec})"
        );
        return finish_reload(agent, old, new, reload_errors);
    }

    // 4. 仅当线程构造期快照段或 hooks 变化且有绑定会话 → replay 历史 → 强制重绑当前受影响会话。
    //    旧线程的会话级 PermissionMode 与 prompt_selection 原样带过去，热重载不重置用户选择。
    let Some(sid) = agent.bound_session_id() else {
        if let Some(thread) = agent.current_thread()
            && model_changed
        {
            thread.config().set_model(new_model_spec.clone());
            maybe_switch_auto_prompt_after_model_change(
                agent,
                &thread,
                new,
                &new_model_spec,
                prev_prompt_snapshot.as_ref(),
            );
        }
        if thread_config_changed || old.hooks != new.hooks {
            agent.sessions().prune_idle_background();
        }
        info!("[zhuye-gui] no bound session; updated configuration takes effect on next bind");
        return finish_reload(agent, old, new, reload_errors);
    };
    let current_mode = agent.sessions().current_permission_mode();
    if !diff.contains(ConfigSection::Model)
        && agent.effective_pinned_effort(Some(sid)).is_none()
        && let Some(thread) = agent.current_thread()
    {
        agent.set_pinned_effort(Some(sid), thread.config().current_effort());
    }
    let preload = match crate::session_replay::replay_for_preload(&sid).await {
        Ok(p) => p,
        Err(e) => {
            let message = format!("session replay failed during configuration reload: {e:#}");
            warn!("[zhuye-gui] {message}; keeping current thread");
            *agent.inner.pending_rebind_error.lock() = Some(message.clone());
            reload_errors.push(message);
            return finish_reload(agent, old, new, reload_errors);
        }
    };
    let override_prompt = prev_prompt_snapshot
        .as_ref()
        .and_then(|snap| snap.override_sel.clone());
    match agent.sessions().rebind_forced_with_restore(
        agent,
        sid,
        preload,
        current_mode,
        override_prompt,
        prev_goal_snapshot,
    ) {
        Ok(()) => {
            if let Some(thread) = agent.current_thread() {
                if let Some(reason) =
                    wait_plugins_bounded(agent, &thread, plugin_ready_timeout).await
                {
                    reload_errors.push(reason);
                }
                sync_restored_goal_after_reload(agent, sid);
                if model_changed {
                    maybe_switch_auto_prompt_after_model_change(
                        agent,
                        &thread,
                        new,
                        &new_model_spec,
                        prev_prompt_snapshot.as_ref(),
                    );
                }
            }
            info!("[zhuye-gui] hot rebind for session {sid} completed or became stale");
        }
        Err(e) => {
            let message = format!("session rebind failed during configuration reload: {e:#}");
            warn!("[zhuye-gui] {message}; new stack applies on next bind");
            *agent.inner.pending_rebind_error.lock() = Some(message.clone());
            reload_errors.push(message);
        }
    }
    finish_reload(agent, old, new, reload_errors)
}

/// 新线程成功绑定后仅移除对应的失败诊断，保留其他未解决的问题。
pub fn clear_pending_rebind(agent: &MinimalAgent) {
    let Some(previous) = agent.inner.pending_rebind_error.lock().take() else {
        return;
    };
    clear_diagnostic(agent, &previous);
}

fn clear_pending_plugin_reload(agent: &MinimalAgent) {
    let Some(previous) = agent.inner.pending_plugin_reload_error.lock().take() else {
        return;
    };
    clear_diagnostic(agent, &previous);
}

fn clear_diagnostic(agent: &MinimalAgent, previous: &str) {
    let base_reason = super::model_spec::compute_degraded_reason(&agent.inner.cfg.read());
    let mut degraded = agent.inner.degraded_reason.lock();
    if let Some(message) = degraded.as_deref() {
        let remaining = if message == previous {
            Some(String::new())
        } else {
            message
                .strip_prefix(&format!("{previous}; "))
                .or_else(|| message.strip_suffix(&format!("; {previous}")))
                .map(str::to_owned)
                .or_else(|| {
                    let (before, after) = message.split_once(&format!("; {previous}; "))?;
                    Some(format!("{before}; {after}"))
                })
        };
        if let Some(remaining) = remaining {
            *degraded = if remaining.is_empty() {
                base_reason
            } else {
                Some(remaining)
            };
        }
    }
}

/// 配置确有变化时向会话广播 `config_reloaded`，让界面与观测路径看到重载结果。
fn emit_config_reloaded(
    agent: &MinimalAgent,
    old: &zhuye_config::ZhuyeConfig,
    new: &zhuye_config::ZhuyeConfig,
) {
    if old == new {
        return;
    }
    let sections = old.diff(new).section_names();
    let path = agent
        .inner
        .host_workspace
        .config_file_path()
        .unwrap_or_else(|| std::path::PathBuf::from("config.toml"));
    agent
        .sessions()
        .emit_session_event(zhuye_protocol::Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            zhuye_protocol::EventMsg::ConfigReloaded(zhuye_protocol::ConfigReloadedEvent {
                path,
                sections_changed: sections,
                at: std::time::SystemTime::now(),
            }),
        ));
}

fn finish_reload(
    agent: &MinimalAgent,
    old: &zhuye_config::ZhuyeConfig,
    new: &zhuye_config::ZhuyeConfig,
    errors: Vec<String>,
) -> Option<String> {
    emit_config_reloaded(agent, old, new);
    let mut combined: Vec<String> = [
        &agent.inner.pending_plugin_reload_error,
        &agent.inner.pending_model_discovery_error,
        &agent.inner.pending_rebind_error,
    ]
    .into_iter()
    .filter_map(|error| error.lock().clone())
    .collect();
    for err in &errors {
        if !combined.contains(err) {
            combined.push(err.clone());
        }
    }
    if !combined.is_empty() {
        *agent.inner.degraded_reason.lock() = Some(combined.join("; "));
    }
    (!errors.is_empty()).then(|| errors.join("; "))
}

#[cfg(test)]
mod max_iter_reload_tests {
    use super::*;

    #[test]
    fn only_max_iterations_change_skips_provider_stack_rebuild() {
        let old = ZhuyeConfig::default();
        let mut new = old.clone();
        new.active.max_iterations = Some(64);
        let diff = old.diff(&new);
        assert!(diff.contains(ConfigSection::Active));
        assert!(active_only_max_iterations_changed(&old, &new));
        assert!(!provider_stack_changed(&diff, &old, &new));

        new.active.group = Some("other".into());
        let diff2 = old.diff(&new);
        assert!(!active_only_max_iterations_changed(&old, &new));
        assert!(provider_stack_changed(&diff2, &old, &new));
    }
}

pub(crate) mod goal;
#[cfg(test)]
mod goal_tests;
mod plugin_wait;
#[cfg(test)]
mod plugin_wait_tests;
#[cfg(test)]
mod prompt_switch_tests;
mod smart_prompt;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wiring_tests;
