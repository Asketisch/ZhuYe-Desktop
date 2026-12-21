//! 运行时插件 UI 插槽提示（`PluginUiHints`）、溢出工件查询、`/btw` 旁白与 `Arena` 盲测宿主服务。

use serde::{Deserialize, Serialize};
use zhuye_plugin::PluginUiSlot;
use zhuye_tools::ToolContext;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 暴露给 GPUI 受控插槽（`ComposerMenu` / `TelemetryTab`）的插件 UI 提示条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUiHintInfo {
    pub plugin: String,
    pub id: String,
    pub slot: String,
    pub label: String,
    pub description: Option<String>,
    pub command: Option<String>,
}

/// 当前会话内超长工具输出溢出定位工件摘要（来自 `AgentThread::spill_registry`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpillArtifactInfo {
    pub artifact_id: String,
    pub tool_name: String,
    pub total_bytes: usize,
    pub path: String,
}

/// 将上游 `PluginUiSlot` 枚举映射为稳定 snake_case 槽位键。
pub(crate) fn plugin_ui_slot_key(slot: PluginUiSlot) -> &'static str {
    match slot {
        PluginUiSlot::ComposerMenu => "composer_menu",
        PluginUiSlot::TelemetryTab => "telemetry_tab",
        PluginUiSlot::ExtensionCenter => "extension_center",
        PluginUiSlot::SidebarPanel => "sidebar_panel",
        PluginUiSlot::StatusBar => "status_bar",
        PluginUiSlot::CommandPalette => "command_palette",
        PluginUiSlot::ToolResultCard => "tool_result_card",
        PluginUiSlot::SettingsPanel => "settings_panel",
    }
}

/// 枚举当前挂载 `PluginRuntime` 声明的全部受控 UI 插槽提示。
pub async fn list_plugin_ui_hints(agent: &MinimalAgent) -> Vec<PluginUiHintInfo> {
    let runtime = agent.plugin_runtime();
    let guard = runtime.lock().await;
    let Some(rt) = guard.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (plugin, hints) in rt.all_ui_hints() {
        for entry in hints.entries {
            let slot = plugin_ui_slot_key(entry.slot).to_string();
            out.push(PluginUiHintInfo {
                plugin: plugin.clone(),
                id: entry.id,
                slot,
                label: entry.label,
                description: entry.description,
                command: entry.command,
            });
        }
    }
    out.sort_by(|a, b| (&a.slot, &a.plugin, &a.id).cmp(&(&b.slot, &b.plugin, &b.id)));
    out
}

/// 列出当前会话线程内已登记的溢出工具工件句柄。
pub fn list_session_spills(agent: &MinimalAgent) -> Vec<SpillArtifactInfo> {
    let Some(thread) = agent.current_thread() else {
        return Vec::new();
    };
    let Some(sid) = thread.config().session_id else {
        return Vec::new();
    };
    thread
        .spill_registry()
        .list_for_session(&sid.to_string())
        .into_iter()
        .map(|loc| SpillArtifactInfo {
            artifact_id: loc.artifact_id,
            tool_name: loc.tool,
            total_bytes: loc.total_bytes,
            path: loc.path.display().to_string(),
        })
        .collect()
}

fn build_plugin_tool_context(agent: &MinimalAgent) -> ToolContext {
    let mut ctx = ToolContext::for_workspace(agent.workspace());
    if let Some(thread) = agent.current_thread() {
        let cfg = thread.config();
        if let Some(sid) = cfg.session_id {
            ctx.session_id = sid;
        }
        ctx.spill_registry = Some(thread.spill_registry());
    }
    ctx
}

fn output_text(out: &zhuye_protocol::ToolOutput) -> String {
    out.content
        .iter()
        .filter_map(|b| match b {
            zhuye_protocol::ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 经由挂载的 `btw` 插件工具发起无历史旁白问答，不写入主会话历史与归档。
pub async fn ask_btw_side_question(
    agent: &MinimalAgent,
    question: String,
    model: Option<String>,
) -> HostResult<String> {
    let trimmed = question.trim().to_string();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "旁白问题不能为空".into(),
        });
    }
    let tool = agent.tools().get("btw").ok_or_else(|| HostError {
        msg: "btw 插件尚未挂载（请先进入会话或开启 btw 内置插件）".into(),
    })?;
    let mut args = serde_json::json!({ "question": trimmed });
    if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args["model"] = serde_json::Value::String(m.to_string());
    }
    let out = tool
        .execute(build_plugin_tool_context(agent), args)
        .await
        .map_err(|e| HostError { msg: e.to_string() })?;
    Ok(output_text(&out))
}

/// 经由 `arena_compare` 插件工具并发对多个模型发起盲测对比，返回结构化对比元信息 JSON。
pub async fn run_arena_compare(
    agent: &MinimalAgent,
    prompt: String,
    models: Vec<String>,
    system: Option<String>,
) -> HostResult<serde_json::Value> {
    let trimmed = prompt.trim().to_string();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: "对比提示词不能为空".into(),
        });
    }
    let tool = agent
        .tools()
        .get("arena_compare")
        .ok_or_else(|| HostError {
            msg: "arena 插件尚未挂载（请先进入会话或开启 arena 内置插件）".into(),
        })?;
    let cleaned_models: Vec<String> = models
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let mut args = serde_json::json!({ "prompt": trimmed });
    if !cleaned_models.is_empty() {
        args["models"] = serde_json::json!(cleaned_models);
    }
    if let Some(sys) = system.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args["system"] = serde_json::Value::String(sys.to_string());
    }
    let out = tool
        .execute(build_plugin_tool_context(agent), args)
        .await
        .map_err(|e| HostError { msg: e.to_string() })?;
    Ok(out.metadata)
}

/// 经由 `arena_vote` 插件工具提交盲测投票并揭晓候选模型真实 spec 与排行榜。
pub async fn submit_arena_vote(
    agent: &MinimalAgent,
    round_id: Option<String>,
    winner: String,
) -> HostResult<serde_json::Value> {
    let tool = agent.tools().get("arena_vote").ok_or_else(|| HostError {
        msg: "arena 插件尚未挂载（请先进入会话或开启 arena 内置插件）".into(),
    })?;
    let mut args = serde_json::json!({ "winner": winner.trim() });
    if let Some(rid) = round_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args["round_id"] = serde_json::Value::String(rid.to_string());
    }
    let out = tool
        .execute(build_plugin_tool_context(agent), args)
        .await
        .map_err(|e| HostError { msg: e.to_string() })?;
    Ok(out.metadata)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_ui_slot_key_covers_all_eight_variants() {
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::ComposerMenu),
            "composer_menu"
        );
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::TelemetryTab),
            "telemetry_tab"
        );
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::ExtensionCenter),
            "extension_center"
        );
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::SidebarPanel),
            "sidebar_panel"
        );
        assert_eq!(plugin_ui_slot_key(PluginUiSlot::StatusBar), "status_bar");
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::CommandPalette),
            "command_palette"
        );
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::ToolResultCard),
            "tool_result_card"
        );
        assert_eq!(
            plugin_ui_slot_key(PluginUiSlot::SettingsPanel),
            "settings_panel"
        );
    }
}
