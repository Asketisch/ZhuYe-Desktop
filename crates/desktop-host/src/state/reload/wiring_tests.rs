//! 配置段接线回归 —— 上游 `ConfigDiff` 口径下,线程构造期快照的段变更必须
//! 对当前会话生效(`reload/tests.rs` 已逼近行数预算,新增用例落在本文件)。

use super::*;
use crate::state::MinimalAgent;

fn cfg(toml: &str) -> zhuye_config::ZhuyeConfig {
    zhuye_config::load_from_str(toml).expect("config parses")
}

fn with_group(extra: &str) -> zhuye_config::ZhuyeConfig {
    cfg(&format!(
        "[[model_group]]\nid = \"openai\"\nendpoint = \"openai\"\nmodel = \"m\"\n\n\
         [active]\ngroup = \"openai\"\n{extra}"
    ))
}

/// 模型接入栈口径随上游 `affects_model_registry`:`[model]` 与
/// `[context_windows]` 变更同样重建 registry —— 此前手抄字段比对漏掉这
/// 两段,改窗口覆盖要等下次切会话才生效。无关段不重建。
#[test]
fn provider_stack_diff_follows_upstream_registry_sections() {
    let base = cfg("");
    let rebuild = |extra: &str| {
        let next = cfg(extra);
        provider_stack_changed(&base.diff(&next), &base, &next)
    };
    assert!(rebuild("[model]\ncontext_window = 128000\n"));
    assert!(rebuild("[context_windows]\n\"m\" = 65536\n"));
    assert!(rebuild(
        "[[model_group]]\nid = \"g\"\nendpoint = \"openai\"\n"
    ));
    assert!(!rebuild("[goal]\nmax_turns = 7\n"), "无关段不得重建接入栈");
}

/// 线程构造期快照的段都进重绑清单:脱敏、压缩、coordinator、web_search key
/// 任一变化即重绑;无关段不打扰当前会话。
#[test]
fn thread_snapshot_diff_covers_sections_read_at_construction() {
    let base = cfg("");
    let rebinds = |extra: &str| thread_snapshot_changed(&base.diff(&cfg(extra)), &base, &base);
    assert!(rebinds("[sanitize]\nenabled = false\n"));
    assert!(rebinds("[compact]\ntrigger_ratio = 0.5\n"));
    assert!(rebinds("[coordinator]\nenabled = true\n"));
    assert!(rebinds("[web_search]\napi_key = \"k\"\n"));
    assert!(!rebinds("[goal]\nmax_turns = 7\n"), "无关段不得强制重绑");
}

/// `[context_windows]` 变更:registry 重建 + 当前会话强制重绑,新线程确实
/// 带上窗口覆盖(此前两步都不发生,GUI 容量卡分母要重启才更新)。
#[tokio::test]
async fn hot_reload_applies_context_window_change_to_bound_session() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();

    let old = with_group("");
    let new = with_group("\n[context_windows]\n\"m\" = 65536\n");
    // 与 `save_config` 同序:新配置先换进内存,重绑时 `construct_thread` 读它。
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    let thread_after = agent.current_thread().unwrap();
    let registry_after = agent.inner.model_registry.lock().clone().unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&registry_before, &registry_after),
        "窗口覆盖属于接入栈,必须重建 registry"
    );
    assert!(
        !std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "窗口覆盖在线程构造时快照,必须强制重绑"
    );
    assert_eq!(
        thread_after
            .config()
            .context_window_override_for("openai/m"),
        Some(65536),
        "重绑后的线程必须读到新的窗口覆盖"
    );
    assert_eq!(agent.bound_session_id(), Some(sid), "会话 id 保持不变");
}

/// 填入 `[web_search].api_key` 后工具立即进共享注册表,删掉即反注册 ——
/// 此前差量同步只在 plugins / routing 变更时触发,填了 key 也要重启。
#[tokio::test]
async fn hot_reload_syncs_web_search_tool_gate_with_api_key() {
    if std::env::var_os("BRAVE_API_KEY").is_some() {
        // 进程 env 已提供 key 时工具门恒开,本用例的前提(无 key 不注册)不成立。
        return;
    }
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    assert!(
        agent.tools().get("web_search").is_none(),
        "未配置 key 时 web_search 不进注册表"
    );

    let without = cfg("");
    let with_key = cfg("[web_search]\napi_key = \"brave-test-key\"\n");
    let _ = hot_reload_provider_stack(&agent, &without, &with_key).await;
    assert!(
        agent.tools().get("web_search").is_some(),
        "保存 key 后 web_search 必须立即注册"
    );

    let _ = hot_reload_provider_stack(&agent, &with_key, &without).await;
    assert!(
        agent.tools().get("web_search").is_none(),
        "删除 key 后 web_search 必须反注册"
    );
}

/// `[sanitize]` 变更强制重绑:脱敏器在线程构造时按该段构建,不重绑则
/// 设置页「输出敏感信息脱敏」开关对当前会话不生效。
#[tokio::test]
async fn hot_reload_detects_sanitize_section_change() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();

    let old = with_group("");
    let new = with_group("\n[sanitize]\nenabled = false\n");
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    let thread_after = agent.current_thread().unwrap();
    assert!(
        !std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "脱敏段变化必须强制重绑"
    );
    assert!(
        std::sync::Arc::ptr_eq(
            &registry_before,
            &agent.inner.model_registry.lock().clone().unwrap()
        ),
        "脱敏不属于接入栈,不得重建 registry"
    );
}

/// `[goal].max_turns` 就地通过 `GoalModePlugin` 热重挂生效，不重建接入栈也不重绑会话。
#[tokio::test]
async fn hot_reload_updates_goal_max_turns_in_place_without_rebind() {
    let agent = MinimalAgent::new_empty_isolated();
    let init = with_group("");
    *agent.inner.cfg.write() = init.clone();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread_before = agent.current_thread().unwrap();
    agent.wait_for_plugins(&thread_before).await.unwrap();
    let registry_before = agent.inner.model_registry.lock().clone().unwrap();
    let gen_before = {
        let rt = agent.plugin_runtime();
        let guard = rt.lock().await;
        guard
            .as_ref()
            .expect("插件运行时已挂载")
            .current_generation()
    };

    let new = with_group("\n[goal]\nmax_turns = 28\n");
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &init, &new).await;

    let thread_after = agent.current_thread().unwrap();
    assert!(
        std::sync::Arc::ptr_eq(&thread_before, &thread_after),
        "[goal] 变更不应强拆重绑当前会话"
    );
    assert!(
        std::sync::Arc::ptr_eq(
            &registry_before,
            &agent.inner.model_registry.lock().clone().unwrap()
        ),
        "[goal] 变更不应重建 registry"
    );
    let gen_after = {
        let rt = agent.plugin_runtime();
        let guard = rt.lock().await;
        guard
            .as_ref()
            .expect("插件运行时已挂载")
            .current_generation()
    };
    assert!(
        gen_after > gen_before,
        "[goal].max_turns 变更应触发 GoalModePlugin 指纹热重挂 (before={gen_before}, after={gen_after})"
    );
}

/// 强制热重载重建 `AgentThread` 时，之前为会话固定的 `ApprovalPolicy` 必须由 `thread_factory` 自动带入新线程。
#[tokio::test]
async fn hot_reload_forced_rebind_preserves_pinned_approval_policy() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    agent.set_pinned_approval_policy(Some(sid), zhuye_protocol::ApprovalPolicy::FullAccess);
    agent.set_pinned_effort(Some(sid), zhuye_protocol::ReasoningEffortMirror::High);
    let thread_before = agent.current_thread().unwrap();
    assert_eq!(
        thread_before.config().current_approval_policy(),
        Some(zhuye_protocol::ApprovalPolicy::FullAccess)
    );
    assert_eq!(
        thread_before.config().current_effort(),
        zhuye_protocol::ReasoningEffortMirror::High
    );

    let old = with_group("");
    let new = with_group("\n[sanitize]\nenabled = false\n");
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    let thread_after = agent.current_thread().unwrap();
    assert!(!std::sync::Arc::ptr_eq(&thread_before, &thread_after));
    assert_eq!(
        thread_after.config().current_approval_policy(),
        Some(zhuye_protocol::ApprovalPolicy::FullAccess),
        "强制重绑重建线程后必须保持固定的 FullAccess 审批策略"
    );
    assert_eq!(
        thread_after.config().current_effort(),
        zhuye_protocol::ReasoningEffortMirror::High,
        "强制重绑重建线程后必须保持固定的 High 思考强度"
    );

    // 未建绑 effort 占位不得泄漏给尚未固定的历史会话
    agent.set_pinned_effort(None, zhuye_protocol::ReasoningEffortMirror::Max);
    let other_sid = zhuye_protocol::ThreadId::new();
    assert_eq!(agent.effective_pinned_effort(Some(other_sid)), None);
    assert_eq!(
        agent.effective_pinned_effort(None),
        Some(zhuye_protocol::ReasoningEffortMirror::Max)
    );
}

/// 未绑定前台会话时触发快照/接入栈热重载，必须清理持有旧配置快照的空闲后台暖线程。
#[tokio::test]
async fn hot_reload_with_unbound_foreground_prunes_idle_background_threads() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let old_thread = agent.current_thread().unwrap();

    // 通过内部降级槽把该会话放到后台保活，并将前台回到未绑定状态。
    agent
        .sessions()
        .demote_to_background_for_test(sid, old_thread.clone());

    let old = with_group("");
    let new = with_group("\n[sanitize]\nenabled = false\n");
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    assert!(
        old_thread.cancel_token().is_cancelled(),
        "未绑定会话热重载后空闲后台旧线程必须被清理并取消"
    );
    // 切回原 sid 时应重建新线程，而非复用持有旧配置快照的后台线程。
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let rebound = agent.current_thread().unwrap();
    assert!(!std::sync::Arc::ptr_eq(&old_thread, &rebound));
}

/// `[token_budget]` 与 `[cache_warming]` 热重载同步到前台与后台保活线程。
#[tokio::test]
async fn hot_reload_syncs_token_budget_and_cache_warming_to_background_threads() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let bg_sid = zhuye_protocol::ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, bg_sid, vec![], None)
        .unwrap();
    let bg_thread = agent.current_thread().unwrap();
    let fg_sid = zhuye_protocol::ThreadId::new();
    agent
        .sessions()
        .rebind(&agent, fg_sid, vec![], None)
        .unwrap();
    let fg_thread = agent.current_thread().unwrap();

    let old = with_group("");
    let new = with_group(
        "\n[token_budget]\nsession_total_tokens = 12345\n[cache_warming]\nenabled = true\n",
    );
    *agent.inner.cfg.write() = new.clone();
    let _ = hot_reload_provider_stack(&agent, &old, &new).await;

    assert_eq!(fg_thread.config().current_token_budget(), Some(12345));
    assert_eq!(bg_thread.config().current_token_budget(), Some(12345));
    assert!(fg_thread.config().cache_warming.settings().enabled);
    assert!(bg_thread.config().cache_warming.settings().enabled);
}

/// `[mcp_servers]` 热重载：配置校验失败时不丢错，返回诊断；无 manager 时的空变更安全幂等。
#[tokio::test]
async fn hot_reload_surfaces_invalid_mcp_config_error() {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let old = with_group("");
    // Stdio 类型缺失 command 触发 `mcp_server_configs()` 校验失败。
    let mut bad = with_group("");
    bad.mcp_servers.servers.insert(
        "broken".to_string(),
        zhuye_config::McpServerEntry {
            transport: zhuye_config::McpTransport::Stdio,
            ..Default::default()
        },
    );
    *agent.inner.cfg.write() = bad.clone();
    let err = hot_reload_provider_stack(&agent, &old, &bad).await;
    assert!(
        err.as_deref()
            .is_some_and(|m| m.contains("MCP config invalid")),
        "无效 MCP server 配置热重载必须暴露错误诊断: {err:?}"
    );
}

/// `notes-recall` 开关切换与 `Pure` 档位会触发线程快照重绑，且直接控制
/// `CrossSessionRecallHook` 是否挂载到新建 `HookEngine`。
#[test]
fn notes_recall_gate_triggers_rebind_and_controls_recall_hook() {
    let base = cfg("");
    let disabled = cfg("[plugins]\ndisabled_plugins = [\"notes-recall\"]\n");
    let pure = cfg("[plugins]\nprofile = \"pure\"\n");
    assert!(
        thread_snapshot_changed(&base.diff(&disabled), &base, &disabled),
        "显式禁用 notes-recall 必须触发重绑"
    );
    assert!(
        thread_snapshot_changed(&base.diff(&pure), &base, &pure),
        "切换至 Pure 档位关闭默认 notes-recall 时必须触发重绑"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let default_engine = zhuye_hooks::HookEngine::new();
    crate::state::construct::register_context_hooks(&default_engine, &base, tmp.path(), "s1", None);
    assert!(
        default_engine.has_active_hook("cross-session-recall"),
        "Standard 默认态应挂载跨会话笔记召回钩子"
    );

    let gated_engine = zhuye_hooks::HookEngine::new();
    crate::state::construct::register_context_hooks(
        &gated_engine,
        &disabled,
        tmp.path(),
        "s1",
        None,
    );
    assert!(
        !gated_engine.has_active_hook("cross-session-recall"),
        "禁用 notes-recall 后不得静默挂载跨会话笔记召回钩子"
    );
}
