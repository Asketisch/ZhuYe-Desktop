//! Plugin v2、`ModelRoutingPlugin`、命令展开与 `deferred_call` 门控单测。

use std::path::PathBuf;
use std::sync::Arc;

use zhuye_hooks::HookEvent;
use zhuye_hooks::event::HookContext;
use zhuye_plugin::{CommandRegistry, LoadedCommand, SharedPluginRuntime};
use zhuye_protocol::{
    Op, PermissionMode, ReasoningEffortMirror, Submission, ThreadId, TurnId, UserInputItem,
};

use super::expand::{expand_submission, expand_with_registry};
use super::{apply_bundled_tool_gates, build_runtime_plugins};
use crate::state::MinimalAgent;

fn submission_with_text(text: &str) -> Submission {
    Submission::user_input(text.to_string())
}

fn first_text(submission: &Submission) -> Option<&str> {
    match &submission.op {
        Op::UserInput { items, .. } => items.iter().find_map(|item| match item {
            UserInputItem::Text { text } => Some(text.as_str()),
            _ => None,
        }),
        _ => None,
    }
}

fn registry_with_command(name: &str, body_file: &std::path::Path) -> CommandRegistry {
    let registry = CommandRegistry::new();
    registry.add_plugin(
        "demo",
        vec![LoadedCommand {
            name: name.to_string(),
            file_path: body_file.to_path_buf(),
            description: None,
            inline_body: None,
        }],
    );
    registry
}

#[tokio::test]
async fn passthrough_when_no_command_matches() {
    let registry = CommandRegistry::new();

    for text in ["plain question", "/unknown args", "/", "  / spaced"] {
        let out = expand_with_registry(&registry, submission_with_text(text)).unwrap();
        assert_eq!(first_text(&out), Some(text), "必须透传: {text}");
        assert_eq!(out.source_command, None);
    }
}

#[tokio::test]
async fn expands_matched_command_and_tags_source() {
    let dir = tempfile::tempdir().unwrap();
    let cmd = dir.path().join("hello.md");
    std::fs::write(&cmd, "---\ndescription: demo\n---\nSay hi to $ARGUMENTS.\n").unwrap();
    let registry = registry_with_command("demo:hello", &cmd);

    let out = expand_with_registry(&registry, submission_with_text("/demo:hello world")).unwrap();
    assert_eq!(first_text(&out), Some("Say hi to world."));
    assert_eq!(out.source_command.as_deref(), Some("demo:hello"));
}

#[tokio::test]
async fn errors_when_command_file_unreadable() {
    let registry = registry_with_command("demo:gone", &PathBuf::from("/nonexistent/hello.md"));

    let err = expand_with_registry(&registry, submission_with_text("/demo:gone")).unwrap_err();
    assert!(err.to_string().contains("demo:gone"));
}

#[tokio::test]
async fn non_user_input_ops_pass_through() {
    let registry = CommandRegistry::new();

    let submission = Submission::with_id("op-1", Op::Compact { instructions: None });
    let out = expand_with_registry(&registry, submission).unwrap();
    assert_eq!(out.id, "op-1");
}

#[tokio::test]
async fn expand_submission_passes_through_when_unmounted() {
    let rt: SharedPluginRuntime = Arc::new(tokio::sync::Mutex::new(None));
    let out = expand_submission(&rt, submission_with_text("/demo:hello world"))
        .await
        .unwrap();
    assert_eq!(first_text(&out), Some("/demo:hello world"));
    assert_eq!(out.source_command, None);
}

#[test]
fn bundled_tool_gates_toggle_deferred_call() {
    let agent = MinimalAgent::new_empty_isolated();
    apply_bundled_tool_gates(&agent);
    assert!(
        agent.tools().get("deferred_call").is_none(),
        "tool-defer 默认关闭时不注册 deferred_call"
    );

    agent.inner.cfg.write().plugins.enabled_plugins = vec!["tool-defer".into()];
    apply_bundled_tool_gates(&agent);
    assert!(
        agent.tools().get("deferred_call").is_some(),
        "启用 tool-defer 后应立即注册 deferred_call"
    );

    agent.inner.cfg.write().plugins.disabled_plugins = vec!["tool-defer".into()];
    apply_bundled_tool_gates(&agent);
    assert!(
        agent.tools().get("deferred_call").is_none(),
        "禁用 tool-defer 后应立即反注册 deferred_call"
    );
}

#[test]
fn disable_plugin_smart_switch_polling_injects_false() {
    let mut cfg = std::collections::HashMap::new();
    cfg.insert(
        "model-routing".to_string(),
        serde_json::json!({ "smart_switch_polling": true, "keep": 1 }),
    );
    let out = super::disable_plugin_smart_switch_polling(&cfg);
    assert_eq!(out["model-routing"]["smart_switch_polling"], false);
    assert_eq!(out["model-routing"]["keep"], 1);
    assert_eq!(out["model-routing@inline"]["smart_switch_polling"], false);
}

#[tokio::test]
async fn plugin_v2_model_routing_forwards_before_model_call_through_bridge() {
    let cfg = zhuye_config::load_from_str(
        r#"
[[model_group]]
id = "anthropic"
endpoint = "anthropic"
api_key = "sk-test"
model = "claude-sonnet-4"

[active]
group = "anthropic"
model = "claude-sonnet-4"

[routing.main.complexity]
high = "anthropic/claude-opus-4"
"#,
    )
    .expect("config");

    let sid = ThreadId::new();
    let (bridge, ready) = crate::state::plugin_hooks::PluginHookBridge::new(
        sid,
        tokio_util::sync::CancellationToken::new(),
    );
    let forwarder_engine = zhuye_hooks::HookEngine::new();
    forwarder_engine.register(crate::state::plugin_hooks::PluginHookForwarder(
        bridge.clone(),
    ));

    let tools = Arc::new(zhuye_tools::ToolRegistry::new());
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    let mcp = Arc::new(zhuye_mcp::McpConnectionManager::new(tx));
    let skills = Arc::new(zhuye_skills::SkillsCatalog::new());
    let registry = crate::state::thread_factory::build_registry(&cfg);
    let factory = Arc::new(zhuye_subagent::SubAgentFactory::new(
        sid,
        "anthropic/claude-sonnet-4",
        registry.clone(),
        None,
        tools.clone(),
        tokio_util::sync::CancellationToken::new(),
        None,
    ));
    let _rt = zhuye_plugin::bootstrap_plugins_v2(
        tools,
        bridge.engine.clone(),
        mcp,
        skills,
        factory,
        zhuye_plugin::PluginBootstrapOptions {
            workspace: std::env::temp_dir(),
            session_id: sid,
            model_registry: registry,
            enabled_plugins: cfg.plugins.enabled_plugins.clone(),
            disabled_plugins: cfg.plugins.disabled_plugins.clone(),
            plugin_configs: cfg.plugins.config.clone(),
            event_tx: None,
            runtime_plugins: build_runtime_plugins(
                &cfg,
                "mock/test-model",
                None,
                None,
                None,
                None,
                None,
            ),
            prompt_sections_sink: None,
            traffic_transforms_sink: None,
            extra: Default::default(),
        },
    )
    .await;
    ready.send_replace(true);
    let _ = forwarder_engine
        .dispatch(&HookEvent::SessionStart {
            session_id: sid,
            config: serde_json::json!({}),
        })
        .await;

    let decision = forwarder_engine
        .dispatch(&HookEvent::BeforeModelCall {
            model_spec: "anthropic/claude-sonnet-4".into(),
            effort: ReasoningEffortMirror::High,
            iteration: 0,
            prompt_chars: 120,
            last_user_text: "deep review".into(),
            needs_tools: true,
            recent_failures: 0,
            visible_tools: Vec::new(),
            max_iterations: 0,
            force_final_answer: false,
            ctx: HookContext {
                session_id: sid,
                turn_id: TurnId::new(),
                workspace: std::env::temp_dir(),
                permission_mode: PermissionMode::Auto,
                approval_policy: None,
            },
        })
        .await;

    assert!(
        matches!(
            decision,
            zhuye_hooks::HookDecision::SwitchModel { ref model_spec, .. }
            if model_spec == "anthropic/claude-opus-4"
        ),
        "BeforeModelCall 必须经过 PluginHookForwarder 到达 ModelRoutingHook, actual={decision:?}"
    );
}

#[tokio::test]
async fn reload_syncs_tool_defer_routing_cache_warming_and_smart_switch() {
    let agent = MinimalAgent::new_empty_isolated();
    let base_toml = r#"
[[model_group]]
id = "anthropic"
endpoint = "anthropic"
model = "claude-sonnet-4"
[[model_group.credentials]]
label = "plan-a"
api_key = "sk-a"
[model_group.credentials.quota]
window_secs = 3600
max_tokens = 1000
check_via = "zhipu"

[active]
group = "anthropic"
model = "claude-sonnet-4"
"#;
    let mut old_cfg = zhuye_config::load_from_str(base_toml).expect("old cfg");
    let mut new_cfg = old_cfg.clone();
    new_cfg.plugins.enabled_plugins.push("tool-defer".into());
    new_cfg.plugins.disabled_plugins.push("smart-switch".into());
    new_cfg.plugins.config.insert(
        "model-routing".into(),
        serde_json::json!({ "auto_tier": false, "hysteresis": 3 }),
    );
    new_cfg.cache_warming = Some(zhuye_config::schema::CacheWarmingSection {
        enabled: Some(true),
        ..Default::default()
    });

    *agent.inner.cfg.write() = old_cfg.clone();
    *agent.inner.model_registry.lock() =
        Some(crate::state::thread_factory::build_registry(&old_cfg));
    crate::state::quota::install_quota_tracker(&agent, &old_cfg);
    crate::state::quota::smart_switch::sync_smart_switch_with_cfg(&agent, &old_cfg);
    assert!(agent.inner.smart_switch.lock().is_some());

    // 更新至 new_cfg：应注册 deferred_call、停用 smart-switch 轮询，并无错误完成热重载
    *agent.inner.cfg.write() = new_cfg.clone();
    let err = crate::state::reload::hot_reload_provider_stack(&agent, &old_cfg, &new_cfg).await;
    assert!(err.is_none(), "hot reload should succeed cleanly: {err:?}");
    assert!(agent.tools().get("deferred_call").is_some());
    assert!(agent.inner.smart_switch.lock().is_none());

    // 反向关闭 tool-defer 后应立即撤销 deferred_call 工具
    old_cfg = new_cfg.clone();
    new_cfg
        .plugins
        .enabled_plugins
        .retain(|p| p != "tool-defer");
    *agent.inner.cfg.write() = new_cfg.clone();
    let err2 = crate::state::reload::hot_reload_provider_stack(&agent, &old_cfg, &new_cfg).await;
    assert!(err2.is_none(), "second reload failed: {err2:?}");
    assert!(agent.tools().get("deferred_call").is_none());
}

#[tokio::test]
async fn user_command_dirs_mounts_workspace_commands() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cmd_dir = dir.path().join(".zhuye").join("commands");
    std::fs::create_dir_all(&cmd_dir).expect("mkdir");
    std::fs::write(
        cmd_dir.join("ship.md"),
        "---\ndescription: Ship build\n---\nDeploy $ARGUMENTS cleanly.\n",
    )
    .expect("write cmd");

    let tools = Arc::new(zhuye_tools::ToolRegistry::new());
    let hooks = Arc::new(zhuye_hooks::HookEngine::new());
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    let mcp = Arc::new(zhuye_mcp::McpConnectionManager::new(tx));
    let skills = Arc::new(zhuye_skills::SkillsCatalog::new());
    let registry = Arc::new(zhuye_llm::ModelRegistry::new());
    let sid = ThreadId::new();
    let factory = Arc::new(zhuye_subagent::SubAgentFactory::new(
        sid,
        "anthropic/claude-sonnet-4",
        registry.clone(),
        None,
        tools.clone(),
        tokio_util::sync::CancellationToken::new(),
        None,
    ));
    let rt = zhuye_plugin::bootstrap_plugins_v2(
        tools,
        hooks,
        mcp,
        skills,
        factory,
        zhuye_plugin::PluginBootstrapOptions {
            workspace: dir.path().to_path_buf(),
            session_id: sid,
            model_registry: registry,
            enabled_plugins: Vec::new(),
            disabled_plugins: Vec::new(),
            plugin_configs: std::collections::HashMap::new(),
            event_tx: None,
            runtime_plugins: Vec::new(),
            prompt_sections_sink: None,
            traffic_transforms_sink: None,
            extra: Default::default(),
        },
    )
    .await;

    super::register_user_commands_for(&rt, dir.path()).await;
    let out = expand_submission(&rt, submission_with_text("/ship prod"))
        .await
        .expect("expand");
    assert_eq!(first_text(&out), Some("Deploy prod cleanly."));
    assert_eq!(out.source_command.as_deref(), Some("ship"));
}

#[tokio::test]
async fn desktop_deliverables_plugin_emits_workspace_changes_on_turn_settled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut init = std::process::Command::new("git");
    crate::win_process::apply_windows_no_window_std(&mut init);
    let init_out = init
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(init_out.status.success());
    std::fs::write(dir.path().join("hello.txt"), "line1\nline2\n").unwrap();

    let tools = Arc::new(zhuye_tools::ToolRegistry::new());
    let hooks = Arc::new(zhuye_hooks::HookEngine::new());
    let (tx, _rx) = tokio::sync::mpsc::channel(8);
    let mcp = Arc::new(zhuye_mcp::McpConnectionManager::new(tx));
    let skills = Arc::new(zhuye_skills::SkillsCatalog::new());
    let registry = Arc::new(zhuye_llm::ModelRegistry::new());
    let sid = ThreadId::new();
    let factory = Arc::new(zhuye_subagent::SubAgentFactory::new(
        sid,
        "anthropic/claude-sonnet-4",
        registry.clone(),
        None,
        tools.clone(),
        tokio_util::sync::CancellationToken::new(),
        None,
    ));
    let _rt = zhuye_plugin::bootstrap_plugins_v2(
        tools.clone(),
        hooks.clone(),
        mcp,
        skills,
        factory,
        zhuye_plugin::PluginBootstrapOptions {
            workspace: dir.path().to_path_buf(),
            session_id: sid,
            model_registry: registry,
            enabled_plugins: Vec::new(),
            disabled_plugins: Vec::new(),
            plugin_configs: std::collections::HashMap::new(),
            event_tx: None,
            runtime_plugins: vec![Arc::new(
                super::deliverables::DesktopDeliverablesPlugin::new(),
            )],
            prompt_sections_sink: None,
            traffic_transforms_sink: None,
            extra: Default::default(),
        },
    )
    .await;

    let present_tool = tools.get("present").expect("present tool");
    present_tool
        .execute(
            zhuye_tools::ToolContext::for_workspace(dir.path().to_path_buf()),
            serde_json::json!({"paths": ["./hello.txt"]}),
        )
        .await
        .expect("present execute");

    let tid = TurnId::new();
    let decision = hooks
        .dispatch(&HookEvent::TurnSettled {
            turn_id: tid,
            workspace: dir.path().to_path_buf(),
            summary: "done".into(),
            tool_calls: 1,
            termination_reason: String::new(),
            total_tokens: 0,
            had_error: false,
            final_assistant_text: String::new(),
            executed_tools: Vec::new(),
            ctx: HookContext {
                session_id: sid,
                turn_id: tid,
                workspace: dir.path().to_path_buf(),
                permission_mode: PermissionMode::Auto,
                approval_policy: None,
            },
        })
        .await;

    let zhuye_hooks::HookDecision::EmitEvent(val) = decision else {
        panic!("期望 EmitEvent(WorkspaceChanges)，实际 {decision:?}");
    };
    let parsed: zhuye_protocol::EventMsg = serde_json::from_value(val).unwrap();
    let zhuye_protocol::EventMsg::WorkspaceChanges(ev) = parsed else {
        panic!("期望 WorkspaceChanges 事件");
    };
    assert_eq!(ev.presented_files, vec!["hello.txt"]);
    assert!(
        ev.files
            .iter()
            .any(|f| f.path == "hello.txt" && f.presented)
    );
}
