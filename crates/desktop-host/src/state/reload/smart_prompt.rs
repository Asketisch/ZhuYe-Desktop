//! 热重载期的 `smart-prompt` 快照捕获、跨重绑策略保留与切模型自动切换通知。

use tracing::info;
use zhuye_config::ZhuyeConfig;

use super::MinimalAgent;

/// 从已挂载线程的 `smart-prompt` 插件读取只读策略快照（插件禁用或未挂载时返回 `None`）。
pub(crate) fn read_smart_prompt_snapshot(
    thread: &zhuye_core::AgentThread,
) -> Option<zhuye_plugin::native::ActivePromptPolicySnapshot> {
    let provider = thread.plugin_snapshot_provider("smart-prompt")?;
    provider
        .snapshot_any()?
        .downcast_ref::<zhuye_plugin::native::ActivePromptPolicySnapshot>()
        .cloned()
}

pub(super) struct PromptReloadSnapshot {
    pub(super) override_sel: Option<zhuye_protocol::PromptSelection>,
    pub(super) effective_sel: zhuye_protocol::PromptSelection,
    pub(super) profile: String,
    pub(super) fallback_reason: Option<String>,
}

pub(super) fn capture_prompt_reload_snapshot(
    agent: &MinimalAgent,
    old: &ZhuyeConfig,
    old_model_spec: &str,
) -> Option<PromptReloadSnapshot> {
    let smart_on = zhuye_plugin::bundled_plugin_enabled_with_profile(
        "smart-prompt",
        old.plugins.profile,
        &old.plugins.enabled_plugins,
        &old.plugins.disabled_plugins,
    );
    if !smart_on {
        return None;
    }
    if agent.bound_session_id().is_some() {
        let thread = agent.current_thread()?;
        let snap = read_smart_prompt_snapshot(&thread)?;
        let resolved = snap
            .library
            .resolve_selection(old_model_spec, &snap.selection);
        let override_sel = (snap.selection != old.prompts).then(|| snap.selection.clone());
        return Some(PromptReloadSnapshot {
            override_sel,
            effective_sel: snap.selection,
            profile: resolved.profile,
            fallback_reason: resolved.fallback_reason,
        });
    }
    let unbound_sel = agent.inner.pending_unbound_prompt_selection.lock().clone();
    let effective_sel = unbound_sel.clone().unwrap_or_else(|| old.prompts.clone());
    let resolved = crate::services::prompts::scan_prompt_library(agent)
        .resolve_selection(old_model_spec, &effective_sel);
    Some(PromptReloadSnapshot {
        override_sel: unbound_sel,
        effective_sel,
        profile: resolved.profile,
        fallback_reason: resolved.fallback_reason,
    })
}

/// 切换模型后判断当前是否处于智能提示词模式；若实际命中的方案或回落态发生变化，则失效缓存并广播切换事件。
pub(super) fn maybe_switch_auto_prompt_after_model_change(
    agent: &MinimalAgent,
    thread: &std::sync::Arc<zhuye_core::AgentThread>,
    cfg: &ZhuyeConfig,
    new_model_spec: &str,
    prev: Option<&PromptReloadSnapshot>,
) {
    if !zhuye_plugin::bundled_plugin_enabled_with_profile(
        "smart-prompt",
        cfg.plugins.profile,
        &cfg.plugins.enabled_plugins,
        &cfg.plugins.disabled_plugins,
    ) {
        return;
    }
    let resolved = if agent.bound_session_id().is_some() {
        let Some(snap) = read_smart_prompt_snapshot(thread) else {
            return;
        };
        if snap.selection != zhuye_protocol::PromptSelection::Auto {
            return;
        }
        snap.library
            .resolve_selection(new_model_spec, &zhuye_protocol::PromptSelection::Auto)
    } else {
        let unbound_sel = agent
            .inner
            .pending_unbound_prompt_selection
            .lock()
            .clone()
            .unwrap_or_else(|| cfg.prompts.clone());
        if unbound_sel != zhuye_protocol::PromptSelection::Auto {
            return;
        }
        crate::services::prompts::scan_prompt_library(agent)
            .resolve_selection(new_model_spec, &zhuye_protocol::PromptSelection::Auto)
    };
    let changed = match prev {
        Some(prev) if prev.effective_sel == zhuye_protocol::PromptSelection::Auto => {
            prev.profile != resolved.profile
                || prev.fallback_reason.is_some() != resolved.fallback_reason.is_some()
        }
        _ => true,
    };
    if !changed {
        return;
    }
    thread.config().invalidate_prompt_cache();
    info!(
        model = %new_model_spec,
        profile = %resolved.profile,
        fallback = ?resolved.fallback_reason,
        "[zhuye-gui] smart prompt switched after model change"
    );
    agent
        .sessions()
        .emit_session_event(zhuye_protocol::Event::new(
            zhuye_protocol::EVENT_ID_NONE,
            zhuye_protocol::EventMsg::PromptSwitched(zhuye_protocol::PromptSwitchedEvent {
                action: "auto_model_switch".into(),
                active_layers: resolved.set.layers,
                selection: zhuye_protocol::PromptSelection::Auto,
                profile: resolved.profile,
                fallback_reason: resolved.fallback_reason,
            }),
        ));
}
