//! `services::prompts` 目录查询、预览与未绑定会话提示词指令测试。

use zhuye_protocol::{EventMsg, PromptAction, PromptSelection, ThreadId};

use super::prompts::*;
use crate::state::MinimalAgent;

#[test]
fn prompt_action_wire_shape() {
    let list: PromptAction = serde_json::from_str(r#"{"type":"list"}"#).unwrap();
    assert!(matches!(list, PromptAction::List));
    assert_eq!(serde_json::to_string(&list).unwrap(), r#"{"type":"list"}"#);

    let switch: PromptAction = serde_json::from_str(r#"{"type":"switch","layer":null}"#).unwrap();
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

    let selection: PromptAction =
        serde_json::from_str(r#"{"type":"select","selection":{"mode":"manual","profile":"gpt"}}"#)
            .unwrap();
    assert!(matches!(
        selection,
        PromptAction::Select {
            selection: Some(PromptSelection::Manual { profile })
        } if profile == "gpt"
    ));

    let save: PromptAction =
        serde_json::from_str(r#"{"type":"save_default","selection":{"mode":"auto"}}"#).unwrap();
    assert!(matches!(
        save,
        PromptAction::SaveDefault {
            selection: PromptSelection::Auto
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
    let (_profile, _fb) = preview_prompt_selection(&agent, &PromptSelection::Auto);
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

#[tokio::test]
async fn unbound_prompt_command_syncs_pending_selection_without_plugin_disabled() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    assert!(agent.bound_session_id().is_none());

    let mut rx = agent.subscribe_session();
    prompt_command(
        &agent,
        PromptAction::Select {
            selection: Some(PromptSelection::Auto),
        },
    )
    .await
    .expect("未绑定态且 smart-prompt 启用时不应失败");

    let ev = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
        .await
        .expect("应发出 PromptSwitched")
        .expect("broadcast 正常");
    match ev.msg {
        EventMsg::PromptSwitched(ps) => assert_eq!(ps.selection, PromptSelection::Auto),
        other => panic!("未绑定占位态不得报 plugin_disabled，实际: {other:?}"),
    }

    prompt_command(&agent, PromptAction::List)
        .await
        .expect("未绑定态 List 应成功");
    let ev_list = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
        .await
        .expect("应发出 PromptList")
        .expect("broadcast 正常");
    assert!(matches!(ev_list.msg, EventMsg::PromptList(_)));

    // 紧接着绑定真实会话，占位提示词选择应被新挂载的 SmartPromptPlugin 继承。
    let sid = ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread = agent.current_thread().unwrap();
    agent.wait_for_plugins(&thread).await.unwrap();
    assert_eq!(
        crate::state::reload::read_smart_prompt_snapshot(&thread)
            .expect("smart-prompt 应已挂载")
            .selection,
        PromptSelection::Auto
    );
}

#[tokio::test]
async fn unbound_prompt_command_reports_plugin_disabled_when_explicitly_disabled() {
    let agent = MinimalAgent::new_empty_isolated();
    {
        let mut cfg = agent.inner.cfg.write();
        cfg.plugins.disabled_plugins.push("smart-prompt".into());
    }
    agent.install_agent_thread().await;

    let mut rx = agent.subscribe_session();
    let res = prompt_command(
        &agent,
        PromptAction::Select {
            selection: Some(PromptSelection::Auto),
        },
    )
    .await;
    assert!(res.is_err(), "显式禁用 smart-prompt 时应返回 Err");
    let ev = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
        .await
        .expect("应发出 Error")
        .expect("broadcast 正常");
    assert!(
        matches!(ev.msg, EventMsg::Error(e) if e.code == "plugin_disabled"),
        "显式禁用时应明确返回 plugin_disabled"
    );
}
