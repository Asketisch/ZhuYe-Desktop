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
}
