//! 桌面端 WASM 插件执行调度器：Epoch 分级超时、熔断保护、多 World 调用与沙箱回归测试。

use std::sync::Arc;

use wasmtime::Store;
use zhuye_plugin_api::{
    MAX_RENDER_PATH_TIMEOUT_MS, PluginHealthState, PluginLogLevel, TrustTier, WasmWorldKind,
};

use super::host_dispatch::DesktopHostState;
use super::loader::LoadedDesktopPlugin;
use super::wasm_engine::{
    ActiveEpochGuard, deadline_ticks, desktop_engine, detect_exported_interfaces, full_linker,
    load_verified_component, mini_linker, record_call_metric, renderer_linker, wit_full, wit_mini,
    wit_renderer,
};
use super::{DesktopPluginManager, manager_arc};
use crate::state::MinimalAgent;

const CIRCUIT_BREAKER_THRESHOLD: u32 = 3;

/// 单次 WASM 调用类型。
#[derive(Debug, Clone)]
pub(crate) enum WasmCall {
    InvokeCommand {
        command_id: String,
        args_json: String,
    },
    RenderView {
        view_id: String,
        ctx_json: String,
    },
    OnAction {
        view_id: String,
        action_id: String,
        payload_json: String,
    },
    OnEvent {
        event_json: String,
    },
    Mention {
        prefix: String,
        query_json: String,
    },
    RenderFence {
        lang: String,
        content: String,
        meta_json: String,
    },
    RenderToolCard {
        tool_name: String,
        payload_json: String,
    },
    RenderCustomCard {
        kind: String,
        payload_json: String,
    },
}

impl WasmCall {
    fn timeout_ms(&self, configured_ms: u64) -> u64 {
        match self {
            Self::Mention { .. } | Self::RenderFence { .. } | Self::RenderToolCard { .. } => {
                configured_ms.min(MAX_RENDER_PATH_TIMEOUT_MS)
            }
            Self::RenderView { .. } | Self::OnAction { .. } => configured_ms.min(5_000),
            Self::InvokeCommand { .. } | Self::OnEvent { .. } | Self::RenderCustomCard { .. } => {
                configured_ms.min(15_000)
            }
        }
    }
}

/// 在阻塞线程池上隔离执行一次 WASM 插件调用（含权限、签名、熔断与 Epoch 超时保护）。
pub(crate) async fn execute_plugin_call(
    agent: &MinimalAgent,
    plugin_id: &str,
    call: WasmCall,
) -> Result<String, String> {
    let mgr = manager_arc(agent);
    let loaded = mgr
        .find_plugin(plugin_id)
        .ok_or_else(|| format!("未找到已加载桌面插件: {plugin_id}"))?;
    let Some(wasm_spec) = loaded.manifest.wasm.clone() else {
        return Err(format!("插件 '{plugin_id}' 为纯声明包，不包含 WASM 运行时"));
    };
    let Some(wasm_path) = loaded.wasm_path.clone() else {
        return Err(format!("插件 '{plugin_id}' 缺少 WASM 入口文件"));
    };

    if matches!(
        mgr.health.read().get(plugin_id),
        Some(PluginHealthState::NeedsConsent)
    ) {
        return Err(format!("插件 '{plugin_id}' 尚未通过权限/未签名运行确认"));
    }
    if let Some(PluginHealthState::Degraded { reason, .. }) = mgr.health.read().get(plugin_id) {
        return Err(format!("插件 '{plugin_id}' 已触发熔断: {reason}"));
    }

    let timeout_ms = call.timeout_ms(wasm_spec.effective_call_timeout_ms());
    let mem_mb = wasm_spec.effective_memory_limit_mb();
    let world_hint = wasm_spec.world;
    let trusted_keys = mgr.trusted_keys_hex.read().clone();
    let require_sig = *mgr.trust_mode.read() == zhuye_config::WasmTrustMode::RequireSignature
        || (loaded.trust_tier == TrustTier::Verified && !trusted_keys.is_empty());
    let config_json = build_redacted_plugin_config_json(agent, &loaded);
    let rt_handle = agent
        .inner
        .tokio_handle
        .read()
        .clone()
        .or_else(|| tokio::runtime::Handle::try_current().ok());
    let agent_c = agent.clone();
    let mgr_c = Arc::clone(&mgr);
    let pid = plugin_id.to_string();
    let declared_perms = loaded.manifest.permissions.clone();

    let result = tokio::task::spawn_blocking(move || {
        run_sync_call(
            agent_c,
            mgr_c,
            pid,
            wasm_path,
            world_hint,
            declared_perms,
            config_json,
            mem_mb,
            timeout_ms,
            trusted_keys,
            require_sig,
            rt_handle,
            call,
        )
    })
    .await
    .map_err(|e| format!("WASM 工作线程异常: {e}"))?;

    match &result {
        Ok(_) => {
            record_call_metric(false);
            mgr.failure_counts.write().remove(plugin_id);
            // 修复原因/依据：调用在途期间插件可能被标为 NeedsConsent 或卸载，回写 Active 不得覆盖之。
            let mut health = mgr.health.write();
            if let Some(state) = health.get_mut(plugin_id)
                && !matches!(state, PluginHealthState::NeedsConsent)
            {
                *state = PluginHealthState::Active;
            }
        }
        Err(err) => {
            record_call_metric(true);
            mgr.push_log(
                plugin_id,
                PluginLogLevel::Error,
                format!("WASM 调用失败: {err}"),
            );
            // 修复原因/依据：此前从健康态 Degraded 读取失败次数，导致未熔断时恒为 1 永远无法触发阈值 3。
            let next_failures = {
                let mut counts = mgr.failure_counts.write();
                let entry = counts.entry(plugin_id.to_string()).or_insert(0);
                *entry = entry.saturating_add(1);
                *entry
            };
            if next_failures >= CIRCUIT_BREAKER_THRESHOLD {
                let mut health = mgr.health.write();
                if let Some(state) = health.get_mut(plugin_id)
                    && !matches!(state, PluginHealthState::NeedsConsent)
                {
                    *state = PluginHealthState::Degraded {
                        reason: err.clone(),
                        failures: next_failures,
                    };
                }
            }
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn run_sync_call(
    agent: MinimalAgent,
    mgr: Arc<DesktopPluginManager>,
    plugin_id: String,
    wasm_path: std::path::PathBuf,
    world_hint: WasmWorldKind,
    declared_permissions: Vec<zhuye_plugin_api::PluginPermission>,
    config_json: String,
    mem_mb: u32,
    timeout_ms: u64,
    trusted_keys: Vec<String>,
    require_sig: bool,
    rt_handle: Option<tokio::runtime::Handle>,
    call: WasmCall,
) -> Result<String, String> {
    let (_sha, component) = load_verified_component(&wasm_path, &trusted_keys, require_sig)?;
    let ifaces = detect_exported_interfaces(&component);
    mgr.exported_ifaces
        .write()
        .insert(plugin_id.clone(), ifaces);

    let engine = desktop_engine()?;
    let make_store = || {
        let host = DesktopHostState::new(
            agent.clone(),
            Arc::clone(&mgr),
            plugin_id.clone(),
            declared_permissions.clone(),
            config_json.clone(),
            mem_mb,
            rt_handle.clone(),
        );
        let mut store = Store::new(engine, host);
        store.limiter(|s| s.limits_mut());
        store.set_epoch_deadline(deadline_ticks(timeout_ms));
        store
    };
    let _guard = ActiveEpochGuard::enter();

    match world_hint {
        WasmWorldKind::DesktopMini => invoke_mini(&mut make_store(), &component, call),
        WasmWorldKind::DesktopRenderer => invoke_renderer(&mut make_store(), &component, call),
        WasmWorldKind::DesktopPlugin => invoke_full(&mut make_store(), &component, call),
        WasmWorldKind::Auto => {
            // 修复原因/依据：每次 world 探测使用全新 Store，避免前一次失败实例化污染资源表或配额状态。
            let mut full_store = make_store();
            if let Ok(inst) = full_linker()?.instantiate(&mut full_store, &component)
                && let Ok(bindings) = wit_full::DesktopPlugin::new(&mut full_store, &inst)
            {
                return dispatch_full(&mut full_store, &bindings, call);
            }
            let mut mini_store = make_store();
            if let Ok(inst) = mini_linker()?.instantiate(&mut mini_store, &component)
                && let Ok(bindings) = wit_mini::DesktopMini::new(&mut mini_store, &inst)
            {
                return dispatch_mini(&mut mini_store, &bindings, call);
            }
            invoke_renderer(&mut make_store(), &component, call)
        }
    }
}

fn invoke_full(
    store: &mut Store<DesktopHostState>,
    component: &wasmtime::component::Component,
    call: WasmCall,
) -> Result<String, String> {
    let bindings = wit_full::DesktopPlugin::instantiate(&mut *store, component, full_linker()?)
        .map_err(|e| format!("实例化 desktop-plugin 失败: {e}"))?;
    dispatch_full(store, &bindings, call)
}

fn invoke_mini(
    store: &mut Store<DesktopHostState>,
    component: &wasmtime::component::Component,
    call: WasmCall,
) -> Result<String, String> {
    let bindings = wit_mini::DesktopMini::instantiate(&mut *store, component, mini_linker()?)
        .map_err(|e| format!("实例化 desktop-mini 失败: {e}"))?;
    dispatch_mini(store, &bindings, call)
}

fn invoke_renderer(
    store: &mut Store<DesktopHostState>,
    component: &wasmtime::component::Component,
    call: WasmCall,
) -> Result<String, String> {
    let bindings =
        wit_renderer::DesktopRenderer::instantiate(&mut *store, component, renderer_linker()?)
            .map_err(|e| format!("实例化 desktop-renderer 失败: {e}"))?;
    dispatch_renderer(store, &bindings, call)
}

fn dispatch_full(
    store: &mut Store<DesktopHostState>,
    bindings: &wit_full::DesktopPlugin,
    call: WasmCall,
) -> Result<String, String> {
    match call {
        WasmCall::InvokeCommand {
            command_id,
            args_json,
        } => bindings
            .zhuye_desktop_commands()
            .call_invoke(store, &command_id, &args_json)
            .map_err(trap_err)?,
        WasmCall::RenderView { view_id, ctx_json } => bindings
            .zhuye_desktop_views()
            .call_render_view(store, &view_id, &ctx_json)
            .map_err(trap_err)?,
        WasmCall::OnAction {
            view_id,
            action_id,
            payload_json,
        } => bindings
            .zhuye_desktop_views()
            .call_on_action(store, &view_id, &action_id, &payload_json)
            .map_err(trap_err)?,
        WasmCall::OnEvent { event_json } => bindings
            .zhuye_desktop_lifecycle()
            .call_on_event(store, &event_json)
            .map_err(trap_err)?
            .map(|()| "{}".to_string()),
        WasmCall::Mention { prefix, query_json } => bindings
            .zhuye_desktop_providers()
            .call_mention(store, &prefix, &query_json)
            .map_err(trap_err)?,
        WasmCall::RenderFence {
            lang,
            content,
            meta_json,
        } => bindings
            .zhuye_desktop_providers()
            .call_render_fence(store, &lang, &content, &meta_json)
            .map_err(trap_err)?,
        WasmCall::RenderToolCard {
            tool_name,
            payload_json,
        } => bindings
            .zhuye_desktop_providers()
            .call_render_tool_card(store, &tool_name, &payload_json)
            .map_err(trap_err)?,
        WasmCall::RenderCustomCard { kind, payload_json } => bindings
            .zhuye_desktop_providers()
            .call_render_custom_card(store, &kind, &payload_json)
            .map_err(trap_err)?,
    }
}

fn dispatch_mini(
    store: &mut Store<DesktopHostState>,
    bindings: &wit_mini::DesktopMini,
    call: WasmCall,
) -> Result<String, String> {
    match call {
        WasmCall::InvokeCommand {
            command_id,
            args_json,
        } => bindings
            .zhuye_desktop_commands()
            .call_invoke(store, &command_id, &args_json)
            .map_err(trap_err)?,
        _ => Err("该 desktop-mini 插件仅支持 commands.invoke".into()),
    }
}

fn dispatch_renderer(
    store: &mut Store<DesktopHostState>,
    bindings: &wit_renderer::DesktopRenderer,
    call: WasmCall,
) -> Result<String, String> {
    match call {
        WasmCall::Mention { prefix, query_json } => bindings
            .zhuye_desktop_providers()
            .call_mention(store, &prefix, &query_json)
            .map_err(trap_err)?,
        WasmCall::RenderFence {
            lang,
            content,
            meta_json,
        } => bindings
            .zhuye_desktop_providers()
            .call_render_fence(store, &lang, &content, &meta_json)
            .map_err(trap_err)?,
        WasmCall::RenderToolCard {
            tool_name,
            payload_json,
        } => bindings
            .zhuye_desktop_providers()
            .call_render_tool_card(store, &tool_name, &payload_json)
            .map_err(trap_err)?,
        WasmCall::RenderCustomCard { kind, payload_json } => bindings
            .zhuye_desktop_providers()
            .call_render_custom_card(store, &kind, &payload_json)
            .map_err(trap_err)?,
        _ => Err("该 desktop-renderer 插件仅支持 providers 扩展回调".into()),
    }
}

fn trap_err(e: wasmtime::Error) -> String {
    format!("WASM 执行异常或超时中断: {e}")
}

fn build_redacted_plugin_config_json(agent: &MinimalAgent, loaded: &LoadedDesktopPlugin) -> String {
    let mut val = agent.read_cfg(|cfg| {
        cfg.plugins
            .config
            .get(&loaded.plugin_id)
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}))
    });
    if let Some(obj) = val.as_object_mut() {
        for secret_field in &loaded.manifest.secret_config_fields {
            obj.remove(secret_field);
        }
    }
    val.to_string()
}
