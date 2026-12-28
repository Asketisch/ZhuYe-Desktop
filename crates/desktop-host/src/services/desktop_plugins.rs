//! 面向前端的桌面端 WASM 插件服务门面（UI 无关）。

use std::path::Path;

use zhuye_plugin_api::{
    DesktopEvent, DesktopPluginSnapshot, DesktopUiEvent, LoadedLocalePack, LoadedThemePack,
    MentionCandidate, PluginHealthState, PluginLogEntry, PluginPermission, UiNode,
    parse_and_validate_ui_tree,
};

use crate::desktop_plugins::wasm_actor::{WasmCall, execute_plugin_call};
use crate::desktop_plugins::{self, dev_links, event_bus, permissions};
pub use crate::desktop_plugins::{WasmDesktopMetrics, wasm_desktop_metrics};
use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 桌面插件完整状态快照（供 GPUI 启动期与刷新期一次读取）。
#[derive(Debug, Clone)]
pub struct DesktopPluginsSnapshot {
    pub plugins: Vec<DesktopPluginSnapshot>,
    pub themes: Vec<LoadedThemePack>,
    pub locales: Vec<LoadedLocalePack>,
    pub errors: Vec<(String, String)>,
}

/// 重新扫描已启用插件的 `desktop.toml`、主题/语言包与签名状态，并广播给前端。
pub fn refresh_desktop_plugins(agent: &MinimalAgent) -> DesktopPluginsSnapshot {
    let (enabled, disabled, trust_mode, trusted_keys) = agent.read_cfg(|cfg| {
        (
            cfg.plugins.enabled_plugins.clone(),
            cfg.plugins.disabled_plugins.clone(),
            cfg.plugins.wasm.trust_mode,
            cfg.plugins.wasm.trusted_public_keys.clone(),
        )
    });
    let mgr = desktop_plugins::manager_arc(agent);
    mgr.sync_wasm_policy(trust_mode, trusted_keys);
    let consent_reqs = mgr.reload_from_disk(&enabled, &disabled);
    let (plugins, themes, locales) = mgr.snapshot();
    let errors = mgr.errors.read().clone();
    desktop_plugins::emit_ui_event(
        agent,
        DesktopUiEvent::RegistryUpdated {
            plugins: plugins.clone(),
            themes: themes.clone(),
            locales: locales.clone(),
        },
    );
    for req in consent_reqs {
        desktop_plugins::emit_ui_event(agent, DesktopUiEvent::ConsentRequested(req));
    }
    DesktopPluginsSnapshot {
        plugins,
        themes,
        locales,
        errors,
    }
}

/// 读取当前内存中的桌面插件快照（不触发磁盘重扫）。
pub fn snapshot_desktop_plugins(agent: &MinimalAgent) -> DesktopPluginsSnapshot {
    let mgr = desktop_plugins::manager_arc(agent);
    let (plugins, themes, locales) = mgr.snapshot();
    let errors = mgr.errors.read().clone();
    DesktopPluginsSnapshot {
        plugins,
        themes,
        locales,
        errors,
    }
}

/// 批准指定桌面插件的权限清单与未签名运行确认（若为社区未签名 `.wasm`），并刷新状态。
pub fn grant_desktop_plugin_permissions(
    agent: &MinimalAgent,
    plugin_id: &str,
    permissions: Vec<PluginPermission>,
    unsigned_accepted: bool,
) -> HostResult<()> {
    let mgr = desktop_plugins::manager_arc(agent);
    let loaded = mgr.find_plugin(plugin_id).ok_or_else(|| HostError {
        msg: format!("未找到已加载桌面插件: {plugin_id}"),
    })?;
    mgr.permissions.grant(
        plugin_id,
        loaded.version,
        loaded.trust_tier,
        permissions,
        unsigned_accepted,
    )?;
    mgr.health.write().insert(
        plugin_id.to_string(),
        zhuye_plugin_api::PluginHealthState::Dormant,
    );
    let _ = refresh_desktop_plugins(agent);
    Ok(())
}

/// 撤销指定桌面插件的全部已授权限并重新标记待授权。
pub fn revoke_desktop_plugin_permissions(agent: &MinimalAgent, plugin_id: &str) -> HostResult<()> {
    let mgr = desktop_plugins::manager_arc(agent);
    mgr.permissions.revoke(plugin_id)?;
    let _ = refresh_desktop_plugins(agent);
    Ok(())
}

/// 清理插件关联的桌面数据（卸载时调用：授权记录、持久化 KV 与加密密钥）。
pub fn clear_desktop_plugin_data(agent: &MinimalAgent, plugin_id: &str) {
    let mgr = desktop_plugins::manager_arc(agent);
    let _ = mgr.permissions.revoke(plugin_id);
    mgr.clear_kv(plugin_id);
    permissions::delete_all_plugin_secrets(plugin_id);
    mgr.health.write().remove(plugin_id);
    mgr.failure_counts.write().remove(plugin_id);
    mgr.exported_ifaces.write().remove(plugin_id);
    mgr.status_items
        .write()
        .retain(|(pid, _), _| pid != plugin_id);
}

/// 读取最近插件日志（可选按 `plugin_id` 过滤）。
pub fn list_desktop_plugin_logs(
    agent: &MinimalAgent,
    plugin_id: Option<&str>,
) -> Vec<PluginLogEntry> {
    let mgr = desktop_plugins::manager_arc(agent);
    let guard = mgr.logs.read();
    guard
        .iter()
        .filter(|e| plugin_id.is_none_or(|id| e.plugin_id == id))
        .cloned()
        .collect()
}

/// 注册本地开发插件目录链接（`TrustTier::LocalDev`），随后刷新桌面插件表。
pub fn register_dev_link(agent: &MinimalAgent, plugin_id: &str, dir: &Path) -> HostResult<()> {
    let root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
        msg: "无法解析插件根目录".into(),
    })?;
    dev_links::upsert_dev_link(&root, plugin_id, dir)?;
    let _ = refresh_desktop_plugins(agent);
    Ok(())
}

/// 移除本地开发插件目录链接并刷新桌面插件表。
pub fn remove_dev_link(agent: &MinimalAgent, plugin_id: &str) -> HostResult<()> {
    let root = zhuye_plugin::default_plugins_root().ok_or_else(|| HostError {
        msg: "无法解析插件根目录".into(),
    })?;
    dev_links::remove_dev_link(&root, plugin_id)?;
    let _ = refresh_desktop_plugins(agent);
    Ok(())
}

/// 重置已熔断插件的健康状态为 `Dormant` 并通知前端刷新。
pub fn reset_desktop_plugin_health(agent: &MinimalAgent, plugin_id: &str) {
    let mgr = desktop_plugins::manager_arc(agent);
    mgr.failure_counts.write().remove(plugin_id);
    mgr.health
        .write()
        .insert(plugin_id.to_string(), PluginHealthState::Dormant);
    let _ = refresh_desktop_plugins(agent);
}

/// 触发指定桌面 WASM 插件命令并返回 JSON 结果字符串。
pub async fn invoke_desktop_command(
    agent: &MinimalAgent,
    plugin_id: &str,
    command_id: &str,
    args: serde_json::Value,
) -> HostResult<String> {
    let args_json = args.to_string();
    execute_plugin_call(
        agent,
        plugin_id,
        WasmCall::InvokeCommand {
            command_id: command_id.to_string(),
            args_json,
        },
    )
    .await
    .map_err(|msg| HostError { msg })
}

/// 请求 WASM 插件渲染指定视图并校验返回的 `UiNode` 树，成功后自动广播给前端。
pub async fn render_desktop_view(
    agent: &MinimalAgent,
    plugin_id: &str,
    view_id: &str,
    ctx: serde_json::Value,
) -> HostResult<UiNode> {
    let res = execute_plugin_call(
        agent,
        plugin_id,
        WasmCall::RenderView {
            view_id: view_id.to_string(),
            ctx_json: ctx.to_string(),
        },
    )
    .await;
    match res {
        Ok(json) => {
            let root = parse_and_validate_ui_tree(&json).map_err(|msg| HostError { msg })?;
            desktop_plugins::emit_ui_event(
                agent,
                DesktopUiEvent::ViewRendered {
                    plugin_id: plugin_id.to_string(),
                    view_id: view_id.to_string(),
                    root: root.clone(),
                },
            );
            Ok(root)
        }
        Err(error) => {
            desktop_plugins::emit_ui_event(
                agent,
                DesktopUiEvent::ViewFailed {
                    plugin_id: plugin_id.to_string(),
                    view_id: view_id.to_string(),
                    error: error.clone(),
                },
            );
            Err(HostError { msg: error })
        }
    }
}

/// 向 WASM 插件回传 SDUI 视图交互动作；若插件返回 `UiNode` JSON 则同步刷新视图树。
pub async fn send_desktop_view_action(
    agent: &MinimalAgent,
    plugin_id: &str,
    view_id: &str,
    action_id: &str,
    payload: serde_json::Value,
) -> HostResult<Option<UiNode>> {
    let raw = execute_plugin_call(
        agent,
        plugin_id,
        WasmCall::OnAction {
            view_id: view_id.to_string(),
            action_id: action_id.to_string(),
            payload_json: payload.to_string(),
        },
    )
    .await
    .map_err(|msg| HostError { msg })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" || trimmed == "{}" {
        return Ok(None);
    }
    let root = parse_and_validate_ui_tree(trimmed).map_err(|msg| HostError { msg })?;
    desktop_plugins::emit_ui_event(
        agent,
        DesktopUiEvent::ViewRendered {
            plugin_id: plugin_id.to_string(),
            view_id: view_id.to_string(),
            root: root.clone(),
        },
    );
    Ok(Some(root))
}

/// 按 `activation_events` 惰性广播桌面事件至匹配的 WASM 插件。
pub async fn dispatch_desktop_event(agent: &MinimalAgent, event: DesktopEvent) {
    let targets = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        event_bus::matching_plugins_for_event(&plugins, &event)
    };
    let Ok(event_json) = serde_json::to_string(&event) else {
        return;
    };
    for pid in targets {
        let agent_c = agent.clone();
        let ev_c = event_json.clone();
        agent.spawn_task(async move {
            let _ =
                execute_plugin_call(&agent_c, &pid, WasmCall::OnEvent { event_json: ev_c }).await;
        });
    }
}

/// 仅向指定插件派发桌面事件（用于深链等带明确目标插件的入口，防止误广播给无关插件）。
pub async fn dispatch_desktop_event_to_plugin(
    agent: &MinimalAgent,
    plugin_id: &str,
    event: DesktopEvent,
) {
    let should_send = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        plugins
            .iter()
            .find(|p| p.plugin_id == plugin_id && p.manifest.wasm.is_some())
            .is_some_and(|p| event_bus::plugin_matches_event(p, &event))
    };
    if !should_send {
        return;
    }
    let Ok(event_json) = serde_json::to_string(&event) else {
        return;
    };
    let _ = execute_plugin_call(agent, plugin_id, WasmCall::OnEvent { event_json }).await;
}

/// 查询注册了 `@prefix` 的 WASM 插件候选列表（100ms 热路径超时上限）。
pub async fn query_desktop_mention(
    agent: &MinimalAgent,
    prefix: &str,
    query: &str,
) -> Vec<MentionCandidate> {
    let pid = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        event_bus::find_mention_provider_plugin(&plugins, prefix)
    };
    let Some(plugin_id) = pid else {
        return Vec::new();
    };
    let query_json = serde_json::json!({ "query": query }).to_string();
    let Ok(raw) = execute_plugin_call(
        agent,
        &plugin_id,
        WasmCall::Mention {
            prefix: prefix.to_string(),
            query_json,
        },
    )
    .await
    else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<MentionCandidate>>(&raw).unwrap_or_default()
}

/// 若有插件注册了 `fence:<lang>`，调用其渲染器返回原生 `UiNode`（失败/超时自动返回 `None` 降级源码块）。
pub async fn render_desktop_fence(
    agent: &MinimalAgent,
    lang: &str,
    content: &str,
    meta: serde_json::Value,
) -> Option<(String, UiNode)> {
    let plugin_id = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        event_bus::find_fence_renderer_plugin(&plugins, lang)
    }?;
    let raw = execute_plugin_call(
        agent,
        &plugin_id,
        WasmCall::RenderFence {
            lang: lang.to_string(),
            content: content.to_string(),
            meta_json: meta.to_string(),
        },
    )
    .await
    .ok()?;
    parse_and_validate_ui_tree(&raw)
        .ok()
        .map(|node| (plugin_id, node))
}

/// 若有插件注册了匹配工具名的卡片渲染器，调用返回原生 `UiNode`。
pub async fn render_desktop_tool_card(
    agent: &MinimalAgent,
    tool_name: &str,
    payload: serde_json::Value,
) -> Option<(String, UiNode)> {
    let plugin_id = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        event_bus::find_tool_renderer_plugin(&plugins, tool_name)
    }?;
    let raw = execute_plugin_call(
        agent,
        &plugin_id,
        WasmCall::RenderToolCard {
            tool_name: tool_name.to_string(),
            payload_json: payload.to_string(),
        },
    )
    .await
    .ok()?;
    parse_and_validate_ui_tree(&raw)
        .ok()
        .map(|node| (plugin_id, node))
}

/// 若有插件注册了匹配 `custom:<kind>` 的对话卡片渲染器，调用返回原生 `UiNode`。
pub async fn render_desktop_custom_card(
    agent: &MinimalAgent,
    kind: &str,
    payload: serde_json::Value,
) -> Option<(String, UiNode)> {
    let plugin_id = {
        let mgr = desktop_plugins::manager_arc(agent);
        let plugins = mgr.plugins.read();
        event_bus::find_custom_card_plugin(&plugins, kind)
    }?;
    let raw = execute_plugin_call(
        agent,
        &plugin_id,
        WasmCall::RenderCustomCard {
            kind: kind.to_string(),
            payload_json: payload.to_string(),
        },
    )
    .await
    .ok()?;
    parse_and_validate_ui_tree(&raw)
        .ok()
        .map(|node| (plugin_id, node))
}
