//! 会话提示词选择、重扫与正文预览服务。

use serde::{Deserialize, Serialize};
use zhuye_protocol::{Op, PromptAction};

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

/// 查询当前模型实际生效的提示词内容。
pub fn get_effective_prompt(agent: &MinimalAgent) -> EffectivePrompt {
    let model = agent.model_spec();
    let thread = agent.inner.thread.lock().clone();
    let set = thread
        .as_ref()
        .map(|thread| thread.config().resolve_prompt(&model).set)
        .unwrap_or_else(|| {
            zhuye_prompt::PromptLibrary::embedded()
                .resolve_selection(&model, &zhuye_protocol::PromptSelection::Default)
                .set
        });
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

fn scan_prompt_library(agent: &MinimalAgent) -> zhuye_prompt::PromptLibrary {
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

/// 同步查询当前提示词可选目录（支持在未启动对话线程前展示全部厂商/模型分组）。
pub fn list_prompt_catalog(agent: &MinimalAgent) -> PromptCatalogSnapshot {
    let groups = zhuye_prompt::tool_catalog();
    let thread = agent.inner.thread.lock().clone();
    if let Some(thread) = thread {
        let spec = thread.config().current_model();
        let lib = thread.config().prompt_library.read().clone();
        let selection = thread.config().current_prompt_selection();
        let resolved = thread.config().resolve_prompt(&spec);
        return PromptCatalogSnapshot {
            available: lib.available_layers(),
            current_spec: spec,
            active_layers: resolved.set.layers,
            selection,
            profile: resolved.profile,
            fallback_reason: resolved.fallback_reason,
            groups,
        };
    }
    let spec = agent.model_spec();
    let lib = scan_prompt_library(agent);
    let resolved = lib.resolve_selection(&spec, &zhuye_protocol::PromptSelection::Default);
    PromptCatalogSnapshot {
        available: lib.available_layers(),
        current_spec: spec,
        active_layers: resolved.set.layers,
        selection: zhuye_protocol::PromptSelection::Default,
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
    let thread = agent.inner.thread.lock().clone();
    let spec = thread
        .as_ref()
        .map_or_else(|| agent.model_spec(), |t| t.config().current_model());
    let resolved = if let Some(thread) = thread {
        thread
            .config()
            .prompt_library
            .read()
            .resolve_selection(&spec, selection)
    } else {
        scan_prompt_library(agent).resolve_selection(&spec, selection)
    };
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
        let _ws_lock = crate::workspace_state::tests::lock_workspace_for_test_blocking();
        let dir = tempfile::tempdir().expect("temp workspace");
        let prompts_dir = dir.path().join(".zhuye").join("prompts");
        std::fs::create_dir_all(&prompts_dir).expect("mkdir prompts");
        std::fs::write(
            prompts_dir.join("team-custom.md"),
            "## system.main\ncustom layer\n",
        )
        .expect("write custom prompt layer");

        let agent = MinimalAgent::new_empty();
        let prev_ws = MinimalAgent::workspace_override();
        agent.set_workspace(dir.path().to_path_buf());

        let snap = list_prompt_catalog(&agent);
        if let Some(prev) = prev_ws {
            agent.set_workspace(prev);
        }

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
}
