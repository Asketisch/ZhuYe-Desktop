//! 上游 `v0.1.29` 插件运行期控制面直连服务。
//!
//! 对应新增的 7 个 serve-local `Op`（`SetPluginEnabled` / `UpdatePluginConfig` / `ReloadPlugins`
//! / `RegisterPromptSection` / `UnregisterPromptSection` / `RegisterCommands` / `UnregisterCommands`）。
//! 注意：上游 `core::submission_loop` 会忽略这 7 个 Op，桌面端直接作用于 `PluginRuntime`
//! 并广播最新 `EventMsg::PluginState`，避免消息落入无应答黑洞。

use std::sync::Arc;

use zhuye_plugin::{LoadedCommand, PromptSectionContributor, SectionPlacement};
use zhuye_protocol::{Event, EventMsg, PluginsConfiguredEvent, RemoteCommandSpec};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const INLINE_NS_PREFIX: &str = "ext-cp:";

struct HostInjectedPromptSection {
    section_id: String,
    placement: SectionPlacement,
    content: String,
}

impl PromptSectionContributor for HostInjectedPromptSection {
    fn section_id(&self) -> &str {
        &self.section_id
    }

    fn placement(&self) -> SectionPlacement {
        self.placement
    }

    fn render_section(&self, _workspace: &std::path::Path, _model_spec: &str) -> Option<String> {
        (!self.content.trim().is_empty()).then(|| self.content.clone())
    }
}

fn emit_plugin_state(agent: &MinimalAgent) -> PluginsConfiguredEvent {
    let cap = super::bundled::plugin_capabilities_snapshot(agent);
    agent
        .inner
        .sessions
        .emit_session_event(Event::new("", EventMsg::PluginState(cap.clone())));
    cap
}

fn parse_placement(raw: &str) -> SectionPlacement {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dynamic_reminder" | "dynamic" => SectionPlacement::DynamicReminder,
        _ => SectionPlacement::FrozenHeader,
    }
}

fn scoped_namespace(namespace: &str) -> HostResult<String> {
    let ns = namespace.trim();
    if ns.is_empty() {
        return Err(HostError {
            msg: "命令命名空间不能为空".into(),
        });
    }
    Ok(format!("{INLINE_NS_PREFIX}{ns}"))
}

/// 在当前挂载的 `PluginRuntime` 中动态启停插件并广播 `EventMsg::PluginState`。
pub async fn set_plugin_enabled_runtime(
    agent: &MinimalAgent,
    plugin_id: &str,
    enabled: bool,
) -> HostResult<PluginsConfiguredEvent> {
    let trimmed = plugin_id.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "plugin_id 不能为空".into(),
        });
    }
    let runtime = agent.plugin_runtime();
    let mut guard = runtime.lock().await;
    let rt = guard.as_mut().ok_or_else(|| HostError {
        msg: "当前会话尚未挂载 PluginRuntime".into(),
    })?;
    rt.set_plugin_enabled(trimmed, enabled).await;
    drop(guard);
    Ok(emit_plugin_state(agent))
}

/// 在当前挂载的 `PluginRuntime` 中更新或合并指定插件配置并触发热重载。
pub async fn update_plugin_config_runtime(
    agent: &MinimalAgent,
    plugin_name: &str,
    config: serde_json::Value,
    replace: bool,
) -> HostResult<PluginsConfiguredEvent> {
    let trimmed = plugin_name.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "plugin_name 不能为空".into(),
        });
    }
    let runtime = agent.plugin_runtime();
    let mut guard = runtime.lock().await;
    let rt = guard.as_mut().ok_or_else(|| HostError {
        msg: "当前会话尚未挂载 PluginRuntime".into(),
    })?;
    rt.update_plugin_config(trimmed, config, replace).await;
    drop(guard);
    Ok(emit_plugin_state(agent))
}

/// 主动触发当前 `PluginRuntime` 代际热重载并广播最新 `EventMsg::PluginState`。
pub async fn reload_plugins_runtime(
    agent: &MinimalAgent,
    immediate: bool,
) -> HostResult<PluginsConfiguredEvent> {
    let runtime = agent.plugin_runtime();
    let mut guard = runtime.lock().await;
    let rt = guard.as_mut().ok_or_else(|| HostError {
        msg: "当前会话尚未挂载 PluginRuntime".into(),
    })?;
    rt.reload_current(immediate).await;
    drop(guard);
    Ok(emit_plugin_state(agent))
}

/// 向当前会话动态注入或更新一条受控提示词段落（在热重载期间自动保留）。
pub async fn register_prompt_section_runtime(
    agent: &MinimalAgent,
    section_id: &str,
    placement: &str,
    content: String,
) -> HostResult<()> {
    let id = section_id.trim();
    if id.is_empty() {
        return Err(HostError {
            msg: "section_id 不能为空".into(),
        });
    }
    let contributor = Arc::new(HostInjectedPromptSection {
        section_id: id.to_string(),
        placement: parse_placement(placement),
        content,
    });
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    if let Some(rt) = guard.as_ref() {
        rt.upsert_external_prompt_section(contributor);
        return Ok(());
    }
    drop(guard);
    let thread = agent.current_thread().ok_or_else(|| HostError {
        msg: "当前无活跃会话线程".into(),
    })?;
    let handle = thread.plugin_prompt_sections_handle();
    let mut sink = handle.write();
    sink.retain(|s| s.section_id() != id);
    sink.push(contributor);
    sink.sort_by(|a, b| a.section_id().cmp(b.section_id()));
    let _ = thread.config().invalidate_prompt_cache();
    Ok(())
}

/// 移除通过控制面动态注入的受控提示词段落。
pub async fn unregister_prompt_section_runtime(
    agent: &MinimalAgent,
    section_id: &str,
) -> HostResult<()> {
    let id = section_id.trim();
    if id.is_empty() {
        return Ok(());
    }
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    if let Some(rt) = guard.as_ref() {
        rt.remove_external_prompt_section(id);
        return Ok(());
    }
    drop(guard);
    if let Some(thread) = agent.current_thread() {
        let handle = thread.plugin_prompt_sections_handle();
        let mut sink = handle.write();
        sink.retain(|s| s.section_id() != id);
        let _ = thread.config().invalidate_prompt_cache();
    }
    Ok(())
}

/// 在受控隔离命名空间内注册纯内存内联 slash 命令（`LoadedCommand::inline`）。
pub async fn register_inline_commands_runtime(
    agent: &MinimalAgent,
    namespace: &str,
    commands: Vec<RemoteCommandSpec>,
) -> HostResult<()> {
    let ns_key = scoped_namespace(namespace)?;
    let loaded: Vec<LoadedCommand> = commands
        .into_iter()
        .filter_map(|spec| {
            let name = spec.name.trim();
            (!name.is_empty()).then(|| LoadedCommand::inline(name, spec.description, spec.body))
        })
        .collect();
    if loaded.is_empty() {
        return Err(HostError {
            msg: "commands 至少需要一条有效命令".into(),
        });
    }
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    let rt = guard.as_ref().ok_or_else(|| HostError {
        msg: "当前会话尚未挂载 PluginRuntime".into(),
    })?;
    let merged = {
        let mut store = agent.inner.inline_commands.lock();
        let entry = store.entry(ns_key.clone()).or_default();
        for cmd in loaded {
            entry.retain(|existing| existing.name != cmd.name);
            entry.push(cmd);
        }
        entry.clone()
    };
    rt.commands_registry().add_plugin(&ns_key, merged);
    Ok(())
}

/// 从受控隔离命名空间移除指定的纯内存内联 slash 命令。
pub async fn unregister_inline_commands_runtime(
    agent: &MinimalAgent,
    namespace: &str,
    names: &[String],
) -> HostResult<()> {
    let ns_key = scoped_namespace(namespace)?;
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    let rt = guard.as_ref().ok_or_else(|| HostError {
        msg: "当前会话尚未挂载 PluginRuntime".into(),
    })?;
    let remaining = {
        let mut store = agent.inner.inline_commands.lock();
        if let Some(entry) = store.get_mut(&ns_key) {
            entry.retain(|cmd| !names.iter().any(|n| n.trim() == cmd.name));
            if entry.is_empty() {
                store.remove(&ns_key);
                Vec::new()
            } else {
                entry.clone()
            }
        } else {
            Vec::new()
        }
    };
    if remaining.is_empty() {
        rt.commands_registry().remove_plugin(&ns_key);
    } else {
        rt.commands_registry().add_plugin(&ns_key, remaining);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn control_plane_validates_inputs_without_runtime() {
        let agent = MinimalAgent::new_empty_isolated();
        assert!(set_plugin_enabled_runtime(&agent, "", true).await.is_err());
        assert!(
            set_plugin_enabled_runtime(&agent, "demo", true)
                .await
                .is_err()
        );
        assert!(
            update_plugin_config_runtime(&agent, "demo", serde_json::json!({}), false)
                .await
                .is_err()
        );
        assert!(reload_plugins_runtime(&agent, true).await.is_err());
        assert!(
            register_prompt_section_runtime(&agent, "", "frozen_header", "x".into())
                .await
                .is_err()
        );
        assert!(
            register_inline_commands_runtime(
                &agent,
                "",
                vec![RemoteCommandSpec {
                    name: "ping".into(),
                    description: None,
                    body: "pong".into(),
                }]
            )
            .await
            .is_err()
        );
        assert!(
            register_inline_commands_runtime(&agent, "sdk", vec![])
                .await
                .is_err()
        );
        assert_eq!(
            parse_placement("dynamic_reminder"),
            SectionPlacement::DynamicReminder
        );
        assert_eq!(
            parse_placement("frozen_header"),
            SectionPlacement::FrozenHeader
        );
    }
}
