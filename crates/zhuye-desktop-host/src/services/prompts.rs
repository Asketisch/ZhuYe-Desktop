//! 会话提示词选择、重扫与正文预览服务。

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zhuye_prompt::PromptLibrary;
use zhuye_protocol::{Op, PromptAction, PromptSelection};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 一段生效的 prompt（section key → 正文）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSection {
    /// section key（如 `system.main`）。
    pub key: String,
    /// section 正文（不含 `##` 标题）。
    pub content: String,
}

/// 当前模型**实际生效**的提示词（按模型匹配后解析的结果）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectivePrompt {
    /// 当前 model spec。
    pub model: String,
    /// 命中的用户层文件名（诊断用，内嵌层不记录）。
    pub layers: Vec<String>,
    /// 生效的 section 列表（缺失的 key 不出现）。
    pub sections: Vec<PromptSection>,
}

/// 解析当前生效的提示词库与选择策略（优先读取已绑定线程挂载的 `smart-prompt` 插件快照，否则回落配置与未绑定占位）。
fn active_prompt_policy(agent: &MinimalAgent) -> (Arc<PromptLibrary>, PromptSelection) {
    let smart_on = agent.read_cfg(|c| {
        zhuye_plugin::bundled_plugin_enabled_with_profile(
            "smart-prompt",
            c.plugins.profile,
            &c.plugins.enabled_plugins,
            &c.plugins.disabled_plugins,
        )
    });
    if agent.bound_session_id().is_some()
        && smart_on
        && let Some(thread) = agent.current_thread()
        && let Some(snap) = crate::state::reload::read_smart_prompt_snapshot(&thread)
    {
        return (snap.library, snap.selection);
    }
    let lib = Arc::new(scan_prompt_library(agent));
    let selection = if !smart_on {
        PromptSelection::Default
    } else if agent.bound_session_id().is_none() {
        agent
            .inner
            .pending_unbound_prompt_selection
            .lock()
            .clone()
            .unwrap_or_else(|| agent.read_cfg(|c| c.prompts.clone()))
    } else {
        agent.read_cfg(|c| c.prompts.clone())
    };
    (lib, selection)
}

/// 查询当前模型实际生效的提示词内容。
pub fn get_effective_prompt(agent: &MinimalAgent) -> EffectivePrompt {
    let model = agent.model_spec();
    let thread = agent.current_thread();
    let (lib, selection) = active_prompt_policy(agent);
    let set = lib.resolve_selection(&model, &selection).set;
    let mut sections: Vec<_> = set
        .sections()
        .filter(|(key, _)| key.starts_with("system."))
        .map(|(key, content)| PromptSection {
            key: key.into(),
            content: content.into(),
        })
        .collect();
    if let Some(thread) = thread.as_ref() {
        if let Some(m4) = &thread.config().m4
            && matches!(
                m4.active_agent_def.source,
                zhuye_agent_def::SystemPromptSource::Custom
            )
            && let Some(main) = sections
                .iter_mut()
                .find(|section| section.key == "system.main")
        {
            main.content = m4.active_agent_def.system_prompt.clone();
        }
        let sources = thread.tools().list_with_source();
        for spec in thread.tools().list_specs() {
            let zhuye_tools::ToolSpec::Function {
                name, description, ..
            } = spec;
            let builtin = sources.iter().any(|(source_name, source)| {
                source_name == &name && *source == zhuye_tools::ToolSource::Builtin
            });
            let key = format!("tool.{name}");
            let content = if builtin {
                set.get_or(&key, &description)
            } else {
                &description
            };
            sections.push(PromptSection {
                key,
                content: content.to_string(),
            });
        }
    }
    sections.sort_by(|a, b| a.key.cmp(&b.key));
    EffectivePrompt {
        model,
        layers: set.layers,
        sections,
    }
}

/// 提示词可选目录快照（供首屏/未绑定会话阶段展示默认/智能/各厂商模型分组与自定义层）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PromptCatalogSnapshot {
    /// 全量可用平铺层名（含 default、内置厂商层、工具变体与用户 `.zhuye/prompts/*.md` 层）。
    pub available: Vec<String>,
    /// 当前激活的模型 spec。
    pub current_spec: String,
    /// 当前实际叠加命中的用户层名。
    pub active_layers: Vec<String>,
    /// 当前会话（或默认）选择策略。
    pub selection: zhuye_protocol::PromptSelection,
    /// 当前解析出的有效档案名。
    pub profile: String,
    /// 若回落默认层，记录回退原因。
    pub fallback_reason: Option<String>,
    /// 工具/厂商 × 模型变体两级目录。
    pub groups: Vec<zhuye_protocol::PromptGroup>,
}

pub(crate) fn scan_prompt_library(agent: &MinimalAgent) -> zhuye_prompt::PromptLibrary {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(home_dir) = zhuye_config::paths::data_path(&["prompts"]) {
        dirs.push(home_dir);
    }
    let ws_prompts = agent.workspace().join(".zhuye").join("prompts");
    dirs.push(ws_prompts);
    let dir_refs: Vec<&std::path::Path> = dirs.iter().map(|p| p.as_path()).collect();
    let legacy = zhuye_config::data_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join("prompts.md")).ok());
    zhuye_prompt::PromptLibrary::scan_dirs(&dir_refs).with_legacy_overrides(legacy.as_deref())
}

/// 预览用提示词段落（标注是否由当前方案定制覆盖默认层）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinPromptSection {
    /// section key（如 `system.main`、`system.plan-mode`、`tool.bash`）。
    pub key: String,
    /// 完整未截断正文（不含 `##` 标题）。
    pub content: String,
    /// 是否由当前方案定制覆盖（`default` 层恒为 `true`；其他方案与默认层有差异时为 `true`）。
    pub is_override: bool,
}

/// 指定提示词方案的完整预览快照（供设置页「内置提示词」浏览）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinPromptPreview {
    /// 方案标识（如 `default`、`glm`、`qwen3.8-max` 或自定义层名）。
    pub profile: String,
    /// 面向 UI 展示的友好名称（单变体叶项去重，如 `GLM`；多变体为 `厂商 · 变体`）。
    pub label: String,
    /// 所属厂商/工具分组名称（`default` 与自定义层为 `None`）。
    pub group_label: Option<String>,
    /// 生效叠加链（从底层到顶层，如 `["default", "qwen", "qwen3.8-max"]`）。
    pub layer_chain: Vec<String>,
    /// 是否属于内置提示词方案（`false` 表示仅来自用户 `.zhuye/prompts/*.md` 自定义层）。
    pub is_builtin: bool,
    /// 若目标方案不存在回落默认层，记录原因。
    pub fallback_reason: Option<String>,
    /// 排序后的全部段落（`system.main` 置顶 → 其他 `system.*` → `tool.*` → 自定义键）。
    pub sections: Vec<BuiltinPromptSection>,
}

/// 格式化提示词方案的展示名称（单变体叶项 `group.label == variant.label` 时去重避免 `GLM · GLM`）。
pub fn format_profile_display_label(
    groups: &[zhuye_protocol::PromptGroup],
    profile: &str,
) -> String {
    for group in groups {
        if let Some(variant) = group.variants.iter().find(|v| v.id == profile) {
            if variant.label == group.label {
                return group.label.clone();
            }
            return format!("{} · {}", group.label, variant.label);
        }
    }
    profile.to_string()
}

/// 按方案 id 解析展示名；若调用方尚无目录快照则零 I/O 回退查询引擎内置目录。
pub fn resolve_profile_display_label(
    groups: &[zhuye_protocol::PromptGroup],
    profile: &str,
) -> String {
    if !groups.is_empty() {
        let formatted = format_profile_display_label(groups, profile);
        if formatted != profile {
            return formatted;
        }
    }
    format_profile_display_label(&zhuye_prompt::tool_catalog(), profile)
}

fn prompt_section_sort_key(key: &str) -> (u8, &str) {
    if key == "system.main" {
        (0, key)
    } else if key.starts_with("system.") {
        (1, key)
    } else if key.starts_with("tool.") {
        (2, key)
    } else {
        (3, key)
    }
}

/// 预览任意内置或自定义提示词方案的完整正文与叠加层链路。
pub fn preview_prompt_profile(agent: &MinimalAgent, profile: &str) -> BuiltinPromptPreview {
    let groups = zhuye_prompt::tool_catalog();
    let (lib, _) = active_prompt_policy(agent);
    let embedded_layers = zhuye_prompt::PromptLibrary::embedded().available_layers();
    let is_builtin = profile == "default" || embedded_layers.iter().any(|l| l == profile);

    let baseline = lib.resolve_selection("", &zhuye_protocol::PromptSelection::Default);
    let selection = if profile == "default" {
        zhuye_protocol::PromptSelection::Default
    } else {
        zhuye_protocol::PromptSelection::Manual {
            profile: profile.to_string(),
        }
    };
    let resolved = lib.resolve_selection("", &selection);

    let group_match = groups.iter().find_map(|g| {
        g.variants
            .iter()
            .find(|v| v.id == profile)
            .map(|_| (g.label.clone(), g.family_layer.clone()))
    });
    let (group_label, family_layer) = group_match
        .map(|(gl, fl)| (Some(gl), Some(fl)))
        .unwrap_or((None, None));

    let mut layer_chain = vec!["default".to_string()];
    if profile != "default" && resolved.fallback_reason.is_none() {
        if let Some(fl) = family_layer
            && fl != "default"
            && fl != profile
        {
            layer_chain.push(fl);
        }
        if !layer_chain.iter().any(|l| l == profile) {
            layer_chain.push(profile.to_string());
        }
    }
    for user_layer in &resolved.set.layers {
        let tagged = format!("{user_layer} (user)");
        if !layer_chain.contains(&tagged) {
            layer_chain.push(tagged);
        }
    }

    let mut sections: Vec<BuiltinPromptSection> = resolved
        .set
        .sections()
        .map(|(key, content)| {
            let is_override = if profile == "default" {
                true
            } else {
                baseline.set.get(key) != Some(content)
            };
            BuiltinPromptSection {
                key: key.to_string(),
                content: content.to_string(),
                is_override,
            }
        })
        .collect();
    sections.sort_by(|a, b| prompt_section_sort_key(&a.key).cmp(&prompt_section_sort_key(&b.key)));

    BuiltinPromptPreview {
        profile: resolved.profile.clone(),
        label: format_profile_display_label(&groups, &resolved.profile),
        group_label,
        layer_chain,
        is_builtin,
        fallback_reason: resolved.fallback_reason,
        sections,
    }
}

/// 同步查询当前提示词可选目录（支持在未启动对话线程前展示全部厂商/模型分组）。
pub fn list_prompt_catalog(agent: &MinimalAgent) -> PromptCatalogSnapshot {
    let groups = zhuye_prompt::tool_catalog();
    let spec = agent.model_spec();
    let thread = agent.current_thread();
    let effective_spec = if agent.bound_session_id().is_some()
        && let Some(t) = thread.as_ref()
    {
        t.config().current_model()
    } else {
        spec
    };
    let (lib, selection) = active_prompt_policy(agent);
    let resolved = lib.resolve_selection(&effective_spec, &selection);
    PromptCatalogSnapshot {
        available: lib.available_layers(),
        current_spec: effective_spec,
        active_layers: resolved.set.layers,
        selection,
        profile: resolved.profile,
        fallback_reason: resolved.fallback_reason,
        groups,
    }
}

/// 按当前模型预解析指定提示词策略将命中的档案名与回退说明（供 UI 智能匹配摘要使用）。
pub fn preview_prompt_selection(
    agent: &MinimalAgent,
    selection: &zhuye_protocol::PromptSelection,
) -> (String, Option<String>) {
    let thread = agent.current_thread();
    let spec = match (&thread, agent.bound_session_id()) {
        (Some(t), Some(_)) => t.config().current_model(),
        _ => agent.model_spec(),
    };
    let (lib, _) = active_prompt_policy(agent);
    let resolved = lib.resolve_selection(&spec, selection);
    (resolved.profile, resolved.fallback_reason)
}

/// 查询指定 `PromptSelection` 在当前工作区与引擎词典中是否合法可用。
pub fn is_prompt_selection_valid(
    agent: &MinimalAgent,
    selection: &zhuye_protocol::PromptSelection,
) -> bool {
    match selection {
        zhuye_protocol::PromptSelection::Default | zhuye_protocol::PromptSelection::Auto => true,
        zhuye_protocol::PromptSelection::Manual { profile } => {
            profile == "default"
                || list_prompt_catalog(agent)
                    .available
                    .iter()
                    .any(|layer| layer == profile)
        }
    }
}

/// 执行提示词层查询、切换或重扫命令，返回 submission id。
pub async fn prompt_command(agent: &MinimalAgent, action: PromptAction) -> HostResult<String> {
    agent
        .submit_op(Op::PromptCommand { action })
        .await
        .map_err(HostError::from)
}

/// 在尚未绑定真实会话时，将桌面持久化的提示词策略静默同步到占位线程（不产生切换通知事件）。
pub fn sync_unbound_prompt_selection(
    agent: &MinimalAgent,
    selection: &zhuye_protocol::PromptSelection,
) -> bool {
    if agent.bound_session_id().is_some()
        || agent.current_thread().is_none()
        || !is_prompt_selection_valid(agent, selection)
    {
        return false;
    }
    let mut slot = agent.inner.pending_unbound_prompt_selection.lock();
    if slot.as_ref() == Some(selection) {
        return false;
    }
    *slot = Some(selection.clone());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_action_wire_shape() {
        let list: PromptAction = serde_json::from_str(r#"{"type":"list"}"#).unwrap();
        assert!(matches!(list, PromptAction::List));
        assert_eq!(serde_json::to_string(&list).unwrap(), r#"{"type":"list"}"#);

        let switch: PromptAction =
            serde_json::from_str(r#"{"type":"switch","layer":null}"#).unwrap();
        assert!(matches!(switch, PromptAction::Switch { layer: None }));
        assert_eq!(
            serde_json::to_string(&switch).unwrap(),
            r#"{"type":"switch","layer":null}"#
        );

        let focused: PromptAction =
            serde_json::from_str(r#"{"type":"switch","layer":"claude"}"#).unwrap();
        match focused {
            PromptAction::Switch { layer } => assert_eq!(layer.as_deref(), Some("claude")),
            other => panic!("wrong variant: {other:?}"),
        }

        let selection: PromptAction = serde_json::from_str(
            r#"{"type":"select","selection":{"mode":"manual","profile":"gpt"}}"#,
        )
        .unwrap();
        assert!(matches!(
            selection,
            PromptAction::Select {
                selection: Some(zhuye_protocol::PromptSelection::Manual { profile })
            } if profile == "gpt"
        ));

        let save: PromptAction =
            serde_json::from_str(r#"{"type":"save_default","selection":{"mode":"auto"}}"#).unwrap();
        assert!(matches!(
            save,
            PromptAction::SaveDefault {
                selection: zhuye_protocol::PromptSelection::Auto
            }
        ));
    }

    #[test]
    fn list_prompt_catalog_exposes_groups_variants_and_custom_layers() {
        let dir = tempfile::tempdir().expect("temp workspace");
        let prompts_dir = dir.path().join(".zhuye").join("prompts");
        std::fs::create_dir_all(&prompts_dir).expect("mkdir prompts");
        std::fs::write(
            prompts_dir.join("team-custom.md"),
            "## system.main\ncustom layer\n",
        )
        .expect("write custom prompt layer");

        let agent = MinimalAgent::new_empty_isolated();
        agent.set_workspace(dir.path().to_path_buf());

        let snap = list_prompt_catalog(&agent);

        assert!(
            snap.groups
                .iter()
                .any(|g| g.id == "claude-code" && g.variants.len() > 1),
            "应包含多模型厂商分组"
        );
        assert!(
            snap.groups
                .iter()
                .any(|g| g.id == "glm" && g.variants.len() == 1),
            "应包含单模型厂商叶项"
        );
        assert!(
            snap.available.iter().any(|l| l == "team-custom"),
            "应包含工作区 .zhuye/prompts/*.md 自定义层"
        );
        let (_profile, _fb) =
            preview_prompt_selection(&agent, &zhuye_protocol::PromptSelection::Auto);
    }

    #[test]
    fn preview_prompt_profile_marks_overrides_dedups_labels_and_orders_system_main_first() {
        let agent = MinimalAgent::new_empty_isolated();
        let groups = zhuye_prompt::tool_catalog();
        assert_eq!(format_profile_display_label(&groups, "glm"), "GLM");
        assert_eq!(
            format_profile_display_label(&groups, "qwen3.8-max"),
            "Qwen · Qwen3.8-Max"
        );

        let def = preview_prompt_profile(&agent, "default");
        assert_eq!(def.profile, "default");
        assert!(def.is_builtin);
        assert_eq!(def.sections[0].key, "system.main");
        assert!(def.sections.iter().all(|s| s.is_override));

        let glm = preview_prompt_profile(&agent, "glm");
        assert_eq!(glm.profile, "glm");
        assert_eq!(glm.label, "GLM");
        assert!(glm.is_builtin);
        assert_eq!(glm.layer_chain, vec!["default", "glm"]);
        assert_eq!(glm.sections[0].key, "system.main");
        assert!(glm.sections[0].is_override);
        assert!(glm.sections[0].content.contains("交互式 CLI 编码工具"));
        assert!(
            glm.sections
                .iter()
                .any(|s| s.key.starts_with("tool.") && !s.is_override),
            "工具说明未覆写时应标为继承默认层"
        );
    }
}
