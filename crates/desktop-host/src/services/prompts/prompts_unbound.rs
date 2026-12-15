//! 未绑定真实会话（首页占位线程 `sid = None`）时的 `smart-prompt` 控制指令宿主兜底实现。

use zhuye_protocol::{
    ErrorEvent, Event, EventMsg, PromptAction, PromptListEvent, PromptSwitchedEvent,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

use super::{is_prompt_selection_valid, list_prompt_catalog};

/// 在本地未绑定真实会话且 `smart-prompt` 启用时处理 `PromptAction`，同步写入 `pending_unbound_prompt_selection`。
pub(in crate::services) async fn handle_unbound(
    agent: &MinimalAgent,
    action: PromptAction,
) -> HostResult<String> {
    let sub_id = uuid::Uuid::new_v4().to_string();
    let smart_on = agent.read_cfg(|c| {
        zhuye_plugin::bundled_plugin_enabled_with_profile(
            "smart-prompt",
            c.plugins.profile,
            &c.plugins.enabled_plugins,
            &c.plugins.disabled_plugins,
        )
    });
    if !smart_on {
        return Err(fail_unbound_prompt(
            agent,
            &sub_id,
            "plugin_disabled",
            "插件 `smart-prompt` 未启用，无法处理 `prompt_command` 控制指令",
            Some(serde_json::json!({ "plugin": "smart-prompt", "op": "prompt_command" })),
        ));
    }

    match action {
        PromptAction::List => {
            let snap = list_prompt_catalog(agent);
            let ev = Event::new(
                &sub_id,
                EventMsg::PromptList(PromptListEvent {
                    available: snap.available,
                    current_spec: snap.current_spec,
                    active_layers: snap.active_layers,
                    selection: snap.selection,
                    profile: snap.profile,
                    fallback_reason: snap.fallback_reason,
                    groups: snap.groups,
                }),
            );
            let _ = agent.global_event_tx().send(ev);
        }
        PromptAction::Switch { layer } => {
            emit_unbound_prompt_switched(agent, &sub_id, layer.as_deref().unwrap_or("reload"));
        }
        PromptAction::Select { selection } => {
            if let Some(sel) = &selection
                && !is_prompt_selection_valid(agent, sel)
            {
                return Err(fail_unbound_prompt(
                    agent,
                    &sub_id,
                    "PROMPT_PROFILE_NOT_FOUND",
                    "提示词方案不存在",
                    None,
                ));
            }
            *agent.inner.pending_unbound_prompt_selection.lock() = selection;
            emit_unbound_prompt_switched(agent, &sub_id, "select");
        }
        PromptAction::SaveDefault { selection } => {
            if !is_prompt_selection_valid(agent, &selection) {
                return Err(fail_unbound_prompt(
                    agent,
                    &sub_id,
                    "PROMPT_SAVE_FAILED",
                    "提示词方案不存在",
                    None,
                ));
            }
            let sel_save = selection.clone();
            crate::state::config_tx::mutate_config(
                agent,
                crate::state::config_tx::ReloadMode::PersistOnly,
                crate::state::config_tx::CatalogSync::ReconcileFromConfig,
                move |cfg| {
                    cfg.prompts = sel_save;
                    Ok(())
                },
            )
            .await?;
            *agent.inner.pending_unbound_prompt_selection.lock() = None;
            emit_unbound_prompt_switched(agent, &sub_id, "save_default");
        }
    }
    Ok(sub_id)
}

fn emit_unbound_prompt_switched(agent: &MinimalAgent, sub_id: &str, action: &str) {
    let snap = list_prompt_catalog(agent);
    let ev = Event::new(
        sub_id,
        EventMsg::PromptSwitched(PromptSwitchedEvent {
            action: action.to_string(),
            active_layers: snap.active_layers,
            selection: snap.selection,
            profile: snap.profile,
            fallback_reason: snap.fallback_reason,
        }),
    );
    let _ = agent.global_event_tx().send(ev);
}

fn fail_unbound_prompt(
    agent: &MinimalAgent,
    sub_id: &str,
    code: &str,
    message: &str,
    details: Option<serde_json::Value>,
) -> HostError {
    let ev = Event::new(
        sub_id,
        EventMsg::Error(ErrorEvent {
            code: code.to_string(),
            message: message.to_string(),
            details,
        }),
    );
    let _ = agent.global_event_tx().send(ev);
    HostError {
        msg: message.to_string(),
    }
}
