use super::*;
use crate::state::MinimalAgent;

#[tokio::test]
async fn successful_model_reload_preserves_unresolved_rebind_diagnostic() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.install_agent_thread().await;
    *agent.inner.pending_rebind_error.lock() = Some("rebind failed".into());
    *agent.inner.degraded_reason.lock() = Some("rebind failed".into());
    let old = zhuye_config::ZhuyeConfig::default();
    let new = cfg_with_group("openai");
    *agent.inner.cfg.write() = new.clone();
    assert!(
        hot_reload_provider_stack(&agent, &old, &new)
            .await
            .is_none()
    );
    assert_eq!(
        agent.agent_status().degraded_reason.as_deref(),
        Some("rebind failed")
    );
}

#[test]
fn reload_diagnostics_include_all_unresolved_errors() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.pending_plugin_reload_error.lock() = Some("plugin failed".into());
    *agent.inner.pending_model_discovery_error.lock() = Some("discovery failed".into());
    *agent.inner.pending_rebind_error.lock() = Some("rebind failed".into());
    assert_eq!(
        finish_reload(
            &agent,
            &zhuye_config::ZhuyeConfig::default(),
            &zhuye_config::ZhuyeConfig::default(),
            vec!["discovery failed".into()],
        )
        .as_deref(),
        Some("discovery failed")
    );
    assert_eq!(
        agent.agent_status().degraded_reason.as_deref(),
        Some("plugin failed; discovery failed; rebind failed")
    );
    agent.inner.pending_model_discovery_error.lock().take();
    clear_diagnostic(&agent, "discovery failed");
    assert_eq!(
        agent.agent_status().degraded_reason.as_deref(),
        Some("plugin failed; rebind failed")
    );
}

#[test]
fn unrelated_reload_keeps_existing_initialization_failure() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.degraded_reason.lock() = Some("thread initialization failed".into());
    assert!(
        finish_reload(
            &agent,
            &zhuye_config::ZhuyeConfig::default(),
            &zhuye_config::ZhuyeConfig::default(),
            vec![],
        )
        .is_none()
    );
    assert_eq!(
        agent.agent_status().degraded_reason.as_deref(),
        Some("thread initialization failed")
    );
}

fn cfg_with_group(group: &str) -> zhuye_config::ZhuyeConfig {
    zhuye_config::load_from_str(&format!(
        "[[model_group]]\nid = \"{group}\"\nendpoint = \"openai\"\nmodel = \"test-model\"\n\n\
         [active]\ngroup = \"{group}\"\n"
    ))
    .expect("config parses")
}

/// 无 model 配置的模型组快照(诚实化:spec 为 stub,降级原因给出指引)。
fn cfg_with_group_no_model(group: &str) -> zhuye_config::ZhuyeConfig {
    zhuye_config::load_from_str(&format!(
        "[[model_group]]\nid = \"{group}\"\nendpoint = \"openai\"\n\n\
         [active]\ngroup = \"{group}\"\n"
    ))
    .expect("config parses")
}

/// 无关段变化不触发重载;模型组段变化触发(rebind 已绑定会话)。
#[tokio::test]
async fn hot_reload_rebuilds_registry_and_rebinds() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();

    // 模型组未变 → 不重建。
    let unchanged = cfg_with_group("anthropic");
    let _ = hot_reload_provider_stack(&agent, &unchanged, &unchanged).await;
    let registry_after_same = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after_same),
        "模型组段未变时不得重建 registry"
    );

    // anthropic → openai → 共享 registry 原地热更新，当前线程不取消、不重建。
    let changed = cfg_with_group("openai");
    let _ = hot_reload_provider_stack(&agent, &unchanged, &changed).await;
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    let thread_after = agent.current_thread().unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "模型组切换应原地更新共享 ModelRegistry，避免破坏在途请求"
    );
    assert!(
        std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "仅切换模型/模型组不得重建或中断当前会话线程"
    );
    assert!(
        !thread_before.cancel_token().is_cancelled(),
        "仅切换模型/模型组不得取消当前会话线程"
    );
    assert_eq!(
        thread_after.config().current_model(),
        "openai/test-model",
        "当前线程下一次请求模型应已同步更新"
    );
    assert_eq!(agent.bound_session_id(), Some(sid), "会话 id 保持不变");
    assert_eq!(
        agent.model_spec(),
        "openai/test-model",
        "model spec 随模型组更新"
    );
}

/// workspace-write:`[sandbox]` 段变更(allow_network / writable_dirs)
/// 必须触发强制重绑 —— 线程配置在 bind 时快照,不重绑则设置页拨动
/// 网络开关对当前会话不生效。模型组段未变 → registry 不得重建。
#[tokio::test]
async fn hot_reload_detects_sandbox_section_change() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();

    let base = "[[model_group]]\nid = \"anthropic\"\nendpoint = \"anthropic\"\nmodel = \"m\"\n\n\
        [active]\ngroup = \"anthropic\"\n";
    let old = zhuye_config::load_from_str(base).unwrap();
    let new =
        zhuye_config::load_from_str(&format!("{base}\n[sandbox]\nallow_network = true\n")).unwrap();
    assert_ne!(old.sandbox, new.sandbox, "测试前提:两边的沙箱段确实不同");
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    let thread_after = agent.current_thread().unwrap();
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "沙箱段变化必须强制重绑(线程配置快照含可写目录与网络)"
    );
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "模型组段未变时不得重建 registry"
    );
    assert_eq!(agent.bound_session_id(), Some(sid), "会话 id 保持不变");
}

/// `[sandbox].protect_git` 变更必须触发重绑并更新线程配置中的 `sandbox_protect_git` 快照。
#[tokio::test]
async fn hot_reload_updates_sandbox_protect_git() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    assert_eq!(thread_before.config().sandbox_protect_git, None);
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();

    let base = "[[model_group]]\nid = \"anthropic\"\nendpoint = \"anthropic\"\nmodel = \"m\"\n\n\
        [active]\ngroup = \"anthropic\"\n";
    let old = zhuye_config::load_from_str(base).unwrap();
    let new =
        zhuye_config::load_from_str(&format!("{base}\n[sandbox]\nprotect_git = false\n")).unwrap();
    *agent.inner.cfg.write() = new.clone();
    assert!(
        hot_reload_provider_stack(&agent, &old, &new)
            .await
            .is_none()
    );

    let thread_after = agent.current_thread().unwrap();
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "[sandbox].protect_git 变化必须强制重绑当前会话线程"
    );
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "模型组段未变时不得重建 registry"
    );
    assert_eq!(thread_after.config().sandbox_protect_git, Some(false));
    assert_eq!(agent.bound_session_id(), Some(sid));
}

/// 诚实化回归:模型组段变化但无任何显式 model → spec 保持 stub,
/// 降级原因给出「有模型组但没 model」的可行动指引(而非编造
/// `openai/gpt-4o` 之类的默认模型名)。
#[tokio::test]
async fn hot_reload_without_model_reports_degraded_reason() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let old = cfg_with_group("anthropic");
    let new = cfg_with_group_no_model("openai");
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;
    assert_eq!(agent.model_spec(), "stub/test");
    let reason = agent.inner.degraded_reason.lock().clone();
    assert!(
        reason.as_deref().is_some_and(|r| r.contains("no model")),
        "降级原因应指向缺 model,实际: {reason:?}"
    );
}

/// 模型组与 model 都齐全 → 降级原因清空。
#[tokio::test]
async fn hot_reload_with_model_clears_degraded_reason() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let old = cfg_with_group_no_model("anthropic");
    let new = cfg_with_group("openai");
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;
    assert_eq!(agent.model_spec(), "openai/test-model");
    assert!(agent.inner.degraded_reason.lock().is_none());
}

/// v1.5:仅 `[active].credential` 变化(同模型组下切 coding plan)
/// 也必须触发热重载 —— 否则 GUI 的 plan 切换对运行中会话不生效。
#[tokio::test]
async fn hot_reload_detects_credential_pin_change() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let old = zhuye_config::load_from_str(
        "[[model_group]]\nid = \"anthropic\"\nendpoint = \"anthropic\"\nmodel = \"m\"\n\n\
         [active]\ngroup = \"anthropic\"\n",
    )
    .unwrap();
    let new = zhuye_config::load_from_str(
        "[[model_group]]\nid = \"anthropic\"\nendpoint = \"anthropic\"\nmodel = \"m\"\n\n\
         [active]\ngroup = \"anthropic\"\ncredential = \"MiniMax\"\n",
    )
    .unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "钉住变化应原地更新共享 registry(apply_to_registry 重设 preferred)，不中断在途请求"
    );
    assert!(agent.inner.pending_model_discovery_error.lock().is_none());
}

/// 未绑定会话时只换 registry,不建新线程。
#[tokio::test]
async fn hot_reload_without_bound_session_only_swaps_registry() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    assert!(agent.bound_session_id().is_none());
    let old = cfg_with_group("anthropic");
    let new = cfg_with_group("openai");
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;
    assert_eq!(agent.model_spec(), "openai/test-model");
}

/// `[model_discovery]` 段变更也必须触发重载 —— 它决定 `model = "free"`
/// 从清单里挑哪个模型(开关 / 偏好 / 免费判定规则)。漏掉这一条,
/// 用户改了发现规则却要等下次切模型组才生效。
#[tokio::test]
async fn hot_reload_detects_model_discovery_change() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let base = "[[model_group]]\nid = \"openai\"\nendpoint = \"openai\"\nmodel = \"gpt-4o\"\n\n\
        [active]\ngroup = \"openai\"\n";
    let old = zhuye_config::load_from_str(base).unwrap();
    let new =
        zhuye_config::load_from_str(&format!("{base}\n[model_discovery]\nprefer = \"code\"\n"))
            .unwrap();
    assert_ne!(
        old.model_discovery, new.model_discovery,
        "测试前提:两边的发现段确实不同"
    );
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "发现规则变更应原地刷新共享 registry 并重新解析 model，不中断在途请求"
    );
    assert!(agent.inner.pending_model_discovery_error.lock().is_none());
}

#[tokio::test]
async fn discovery_retries_unchanged_config_and_refreshes_changed_endpoint() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    let first = MockServer::start().await;
    let available = Arc::new(AtomicBool::new(false));
    let responder = available.clone();
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(move |_: &wiremock::Request| {
            if responder.load(Ordering::SeqCst) {
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"data": [{"id": "first-free"}]}))
            } else {
                ResponseTemplate::new(500)
            }
        })
        .mount(&first)
        .await;
    let second = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"data": [{"id": "second-free"}]})),
        )
        .mount(&second)
        .await;
    let config = |url: &str| {
        zhuye_config::load_from_str(&format!(
        "[[model_group]]\nid = \"openai\"\nendpoint = \"openai\"\nmodel = \"free\"\napi_key = \"test\"\nbase_url = \"{url}\"\n\n\
         [active]\ngroup = \"openai\"\n\n\
         [model_discovery]\nalways_free = [\"first-free\", \"second-free\"]\n"
    )).unwrap()
    };
    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.install_agent_thread().await;
    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    let old_thread = agent.current_thread().unwrap();
    let old_registry = agent.inner.model_registry.lock().clone().unwrap();
    let old = zhuye_config::ZhuyeConfig::default();
    let first_cfg = config(&first.uri());
    *agent.inner.cfg.write() = first_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &old, &first_cfg)
            .await
            .is_some()
    );
    assert_eq!(agent.model_spec(), "stub/test");
    assert!(agent.inner.pending_model_discovery_error.lock().is_some());
    assert!(Arc::ptr_eq(
        &old_thread,
        agent.current_thread().as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        &old_registry,
        agent.inner.model_registry.lock().as_ref().unwrap()
    ));
    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    assert_eq!(agent.agent_status().model, "stub/test");
    available.store(true, Ordering::SeqCst);
    assert!(
        hot_reload_provider_stack(&agent, &first_cfg, &first_cfg)
            .await
            .is_none()
    );
    assert_eq!(agent.model_spec(), "openai/first-free");
    assert!(!Arc::ptr_eq(
        &old_thread,
        agent.current_thread().as_ref().unwrap()
    ));
    assert_eq!(agent.agent_status().model, "openai/first-free");
    assert!(agent.inner.pending_model_discovery_error.lock().is_none());
    let second_cfg = config(&second.uri());
    *agent.inner.cfg.write() = second_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &first_cfg, &second_cfg)
            .await
            .is_none()
    );
    assert_eq!(agent.model_spec(), "openai/second-free");
    available.store(false, Ordering::SeqCst);
    let startup_agent = MinimalAgent::new_empty();
    *startup_agent.inner.cfg.write() = first_cfg.clone();
    startup_agent.install_agent_thread().await;
    assert!(
        startup_agent
            .inner
            .pending_model_discovery_error
            .lock()
            .is_some()
    );
    available.store(true, Ordering::SeqCst);
    assert!(
        hot_reload_provider_stack(&startup_agent, &first_cfg, &first_cfg)
            .await
            .is_none()
    );
    assert_eq!(startup_agent.model_spec(), "openai/first-free");
}

#[tokio::test]
async fn routing_policy_effort_routes_and_prompt_guard_are_wired_and_reloaded() {
    use zhuye_llm::Role;
    use zhuye_protocol::ReasoningEffortMirror;

    let initial = zhuye_config::load_from_str(
        r#"
[[model_group]]
id = "openai"
endpoint = "openai"
model = "base-model"

[[model_group]]
id = "fb"
endpoint = "openai"
model = "fb-model"

[active]
group = "openai"

[routing.main]
primary = "openai/base-model"
fallbacks = ["fb/fb-model"]

[routing.main.complexity]
high = "fb/fb-model"
"#,
    )
    .expect("config parses");

    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = initial.clone();
    agent.install_agent_thread().await;

    let initial_thread = agent.current_thread().unwrap();
    {
        let policy_guard = initial_thread.config().policy.read();
        let policy_main = policy_guard.resolve(Role::Main);
        assert_eq!(policy_main.primary, "openai/base-model");
        assert_eq!(policy_main.fallbacks, vec!["fb/fb-model".to_string()]);
    }
    assert_eq!(
        initial_thread
            .config()
            .effort_model_route(ReasoningEffortMirror::High)
            .as_deref(),
        Some("fb/fb-model")
    );
    assert!(initial_thread.config().prompt_guard.is_some());
    assert!(agent.inner.tools.guard_stats_snapshot().is_some());

    // 绑定真实会话后，热重载关闭 prompt_guard 与调整 complexity 必须同步到新线程与 tools。
    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    let updated = zhuye_config::load_from_str(
        r#"
[[model_group]]
id = "openai"
endpoint = "openai"
model = "base-model"
[[model_group]]
id = "fb"
endpoint = "openai"
model = "fb-model"
[active]
group = "openai"
[routing.main]
primary = "openai/base-model"
fallbacks = []
[routing.main.complexity]
low = "fb/fb-model"
[prompt_guard]
enabled = false
"#,
    )
    .expect("updated config parses");
    *agent.inner.cfg.write() = updated.clone();
    assert!(
        hot_reload_provider_stack(&agent, &initial, &updated)
            .await
            .is_none()
    );

    let updated_thread = agent.current_thread().unwrap();
    assert!(updated_thread.config().prompt_guard.is_none());
    assert!(agent.inner.tools.guard_stats_snapshot().is_none());
    assert_eq!(
        updated_thread
            .config()
            .effort_model_route(ReasoningEffortMirror::Low)
            .as_deref(),
        Some("fb/fb-model")
    );
    assert!(
        updated_thread
            .config()
            .policy
            .read()
            .resolve(Role::Main)
            .fallbacks
            .is_empty()
    );
}
