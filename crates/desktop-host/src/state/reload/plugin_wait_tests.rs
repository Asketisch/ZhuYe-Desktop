//! 热重载对插件就绪等待的上限:挂载卡死时重载必须按时返回,不得带着配置写锁
//! 与会话切换锁无限等待。线上事故:自动 Failover 触发的重载之后,切模型 /
//! 调思考强度 / 改权限全部无声挂起,`config.toml` 再未被写过。

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;
use zhuye_config::ZhuyeConfig;
use zhuye_core::AgentThread;
use zhuye_protocol::ThreadId;

use super::*;
use crate::state::MinimalAgent;
use crate::state::plugin_hooks::{PluginHookBridge, PluginHookSlot};

/// 测试用的就绪等待上限;真实上限见 `PLUGIN_READY_TIMEOUT`。
const BOUND: Duration = Duration::from_secs(1);
/// 重载允许的最长真实耗时(远大于 `BOUND`,只用于断言「没有被挂死」)。
const WALL_LIMIT: Duration = Duration::from_secs(30);

fn cfg_with_group(group: &str) -> ZhuyeConfig {
    zhuye_config::load_from_str(&format!(
        "[[model_group]]\nid = \"{group}\"\nendpoint = \"openai\"\nmodel = \"test-model\"\n\n\
         [active]\ngroup = \"{group}\"\n"
    ))
    .expect("config parses")
}

async fn agent_with_bound_session() -> (MinimalAgent, ThreadId) {
    let agent = MinimalAgent::new_empty();
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    (agent, sid)
}

/// 把一个插件桥装成当前线程的挂载槽位。
fn install_slot(
    agent: &MinimalAgent,
    thread: &Arc<AgentThread>,
    sid: ThreadId,
) -> (Arc<PluginHookBridge>, tokio::sync::watch::Sender<bool>) {
    let (bridge, ready) = PluginHookBridge::new(sid, thread.cancel_token().clone());
    *agent.inner.plugin_hook_slot.lock() = Some(PluginHookSlot {
        thread: Arc::downgrade(thread),
        bridge: bridge.clone(),
        activate: watch::channel(false).0,
    });
    (bridge, ready)
}

/// 就绪与「挂载自行结束」都不算超时;只有等不到就绪才报告原因。
#[tokio::test]
async fn bounded_wait_reports_only_timeouts() {
    let (agent, sid) = agent_with_bound_session().await;
    let thread = agent.current_thread().unwrap();
    let (_bridge, ready) = install_slot(&agent, &thread, sid);

    // 发送端仍在手里且未置位:到点必须返回超时原因。
    let started = Instant::now();
    let reason = wait_plugins_bounded(&agent, &thread, Duration::from_millis(100)).await;
    assert!(started.elapsed() < WALL_LIMIT);
    assert!(
        reason.as_deref().is_some_and(|r| r.contains("插件挂载")),
        "等不到就绪应报告超时: {reason:?}"
    );

    ready.send_replace(true);
    assert_eq!(
        wait_plugins_bounded(&agent, &thread, BOUND).await,
        None,
        "就绪后立即返回"
    );

    drop(ready);
    assert_eq!(
        wait_plugins_bounded(&agent, &thread, BOUND).await,
        None,
        "挂载自行结束沿用原语义:不阻断"
    );
}

/// 旧线程的插件桥永不就绪:重绑前的等待到点即放行(只记日志),模型栈照常重建。
#[tokio::test]
async fn previous_thread_never_ready_does_not_block_reload() {
    let (agent, sid) = agent_with_bound_session().await;
    let thread = agent.current_thread().unwrap();
    let (_bridge, _never_ready) = install_slot(&agent, &thread, sid);

    let started = Instant::now();
    let error = hot_reload_provider_stack_bounded(
        &agent,
        &cfg_with_group("anthropic"),
        &cfg_with_group("openai"),
        BOUND,
    )
    .await;
    assert!(started.elapsed() < WALL_LIMIT, "重载被永不就绪的插件桥挂死");
    assert_eq!(agent.model_spec(), "openai/test-model", "模型栈照常重建");
    assert!(error.is_none(), "旧线程未就绪不算重载失败: {error:?}");
}

/// 重绑后的新线程挂载卡在别处占着的挂载锁上:重载仍按时返回并如实报告原因,
/// 配置与模型栈已生效(只是插件未就绪)。
#[tokio::test]
async fn stuck_mount_on_rebound_thread_is_reported_not_hung() {
    let (agent, _sid) = agent_with_bound_session().await;
    // 占住插件挂载锁:新线程的挂载任务卡在取锁,其插件桥永不就绪。
    let _hold_mount_lock = agent.inner.plugin_mount_lock.lock().await;

    let old = cfg_with_group("anthropic");
    let mut new = cfg_with_group("openai");
    // 叠加线程快照级变更（如沙箱策略）才会触发强制重绑并挂载新线程插件桥。
    new.sandbox.protect_git = Some(!old.sandbox.protect_git.unwrap_or(false));
    let started = Instant::now();
    let error = hot_reload_provider_stack_bounded(&agent, &old, &new, BOUND).await;
    assert!(started.elapsed() < WALL_LIMIT, "重载被卡死的挂载无限期挂住");
    let error = error.expect("新线程插件未就绪必须如实报告");
    assert!(error.contains("插件挂载"), "原因应指向插件挂载: {error}");
    assert_eq!(
        agent.model_spec(),
        "openai/test-model",
        "配置与模型栈已生效"
    );
    assert!(
        agent
            .agent_status()
            .degraded_reason
            .as_deref()
            .is_some_and(|r| r.contains("插件挂载")),
        "降级原因应提示插件未就绪: {:?}",
        agent.agent_status().degraded_reason
    );

    // 挂载最终就绪后,仅移除超时提示,保留其他未解决诊断。
    *agent.inner.degraded_reason.lock() = Some(format!("其他诊断; {error}"));
    clear_plugin_wait_timeout(&agent.inner);
    assert_eq!(
        agent.agent_status().degraded_reason.as_deref(),
        Some("其他诊断")
    );
}

/// `plugins_changed` 时挂载锁被占住:重载按时跳过插件重载并写入 `pending_plugin_reload_error`,
/// 后续模型栈重建与重绑照常完成。
#[tokio::test]
async fn plugins_changed_with_stuck_mount_lock_does_not_hang_reload() {
    let (agent, _sid) = agent_with_bound_session().await;
    let _hold_mount_lock = agent.inner.plugin_mount_lock.lock().await;

    let old = cfg_with_group("anthropic");
    let new = zhuye_config::load_from_str(
        "[[model_group]]\nid = \"openai\"\nendpoint = \"openai\"\nmodel = \"test-model\"\n\n\
         [active]\ngroup = \"openai\"\n\n\
         [goal]\nmax_turns = 12\n",
    )
    .expect("config parses");

    let started = Instant::now();
    let error = hot_reload_provider_stack_bounded(&agent, &old, &new, BOUND).await;
    assert!(
        started.elapsed() < WALL_LIMIT,
        "plugins_changed 被挂载锁挂死"
    );
    let error = error.expect("挂载锁超时必须如实报告");
    assert!(error.contains("插件挂载锁"), "unexpected error: {error}");
    assert!(
        agent.inner.pending_plugin_reload_error.lock().is_some(),
        "应登记 pending_plugin_reload_error 以便下次配置重载重试"
    );
    assert_eq!(agent.model_spec(), "openai/test-model");
}

/// 插件钩子长期持有 `reload_gate` 读锁时,`reload_plugins_v2_with_scope_bounded` 按时返回错误。
#[tokio::test]
async fn reload_gate_held_times_out_instead_of_hanging() {
    let (agent, sid) = agent_with_bound_session().await;
    let thread = agent.current_thread().unwrap();
    let (bridge, _ready) = install_slot(&agent, &thread, sid);
    let _read = bridge.reload_gate.read().await;
    let ctx = crate::state::plugins::PluginRuntimeContext {
        workspace: agent.workspace(),
        session_id: sid,
        model_registry: zhuye_llm::ModelRegistry::new().into(),
        tools: agent.tools(),
        hooks: thread.hook_engine(),
        mcp: crate::mcp::new_plugin_mcp_manager(
            agent.tools(),
            agent.inner.mcp_elicitations.lock().clone(),
            agent.global_event_tx(),
        ),
        skills: std::sync::Arc::new(zhuye_skills::SkillsCatalog::new()),
        factory: std::sync::Arc::new(zhuye_subagent::SubAgentFactory::new(
            sid,
            "stub/test",
            zhuye_llm::ModelRegistry::new().into(),
            None,
            agent.tools(),
            thread.cancel_token().clone(),
            None,
        )),
        event_tx: tokio::sync::mpsc::channel(4).0,
        status: crate::state::plugin_status::PluginStatus::new(&agent),
        owner: std::sync::Arc::downgrade(&thread),
        bridge: bridge.clone(),
        memory_editor: None,
    };
    *agent.inner.plugin_runtime_context.lock() = Some(ctx);

    let cfg = cfg_with_group("openai");
    let started = Instant::now();
    let res = crate::state::plugins::reload_plugins_v2_with_scope_bounded(
        &agent,
        &cfg,
        false,
        false,
        true,
        false,
        None,
        None,
        Duration::from_millis(100),
    )
    .await;
    assert!(started.elapsed() < WALL_LIMIT);
    let err = res.expect_err("reload_gate 读锁占用时必须超时返回");
    assert!(err.to_string().contains("重载门禁"), "unexpected: {err}");
}

/// `finish_reload` 在存在其他 `pending_*` 时不得吞掉本次临时错误（如挂载超时）。
#[test]
fn finish_reload_merges_pending_and_current_errors() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.pending_plugin_reload_error.lock() = Some("plugin failed".into());
    let timeout = "插件挂载未在 30 秒内就绪，已停止等待；插件就绪前该会话的回合会排队".to_string();
    let _ = finish_reload(
        &agent,
        &zhuye_config::ZhuyeConfig::default(),
        &zhuye_config::ZhuyeConfig::default(),
        vec![timeout.clone()],
    );
    let degraded = agent.agent_status().degraded_reason.unwrap();
    assert!(degraded.contains("plugin failed"), "{degraded}");
    assert!(degraded.contains(&timeout), "{degraded}");
}
