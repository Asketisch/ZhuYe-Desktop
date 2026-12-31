//! `SessionCoordinator` 换绑、后台保活复用与强制清场回归测试。

use std::sync::Arc;
use std::sync::atomic::Ordering;

use zhuye_protocol::{PermissionMode, ThreadId};

use super::MAX_BACKGROUND_THREADS;
use super::rebind::{
    rebind_session, rebind_session_forced, rebind_session_with, rebind_session_with_recovery,
};
use crate::state::MinimalAgent;

#[tokio::test]
async fn rebind_updates_bound_id_and_ready() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    assert!(agent.bound_session_id().is_none(), "install 不绑定 id");
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).expect("rebind 不应失败");
    assert_eq!(agent.bound_session_id(), Some(sid));
    assert!(
        agent.sessions().current_thread().is_some(),
        "thread 槽必须非空"
    );
}

#[tokio::test]
async fn rebind_same_id_is_noop() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    let thread1 = agent.sessions().current_thread();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    let thread2 = agent.sessions().current_thread();
    assert!(
        Arc::ptr_eq(thread1.as_ref().unwrap(), thread2.as_ref().unwrap()),
        "同 id 二次 rebind 必须短路(thread Arc 不变)"
    );
}

#[tokio::test]
async fn same_session_rebind_retries_pending_configuration() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    let old = agent.sessions().current_thread().unwrap();
    *agent.inner.pending_rebind_error.lock() = Some("rebind probe".into());
    *agent.inner.degraded_reason.lock() = Some("other issue; rebind probe".into());
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    assert!(!Arc::ptr_eq(
        &old,
        agent.sessions().current_thread().as_ref().unwrap()
    ));
    assert!(agent.inner.pending_rebind_error.lock().is_none());
    assert_eq!(
        agent.inner.degraded_reason.lock().as_deref(),
        Some("other issue")
    );
}

#[tokio::test]
async fn stale_forced_rebind_does_not_restore_previous_session() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let previous = ThreadId::new();
    let current = ThreadId::new();
    rebind_session(agent.sessions(), &agent, previous, vec![], None).unwrap();
    rebind_session(agent.sessions(), &agent, current, vec![], None).unwrap();
    let thread = agent.sessions().current_thread().unwrap();
    rebind_session_forced(agent.sessions(), &agent, previous, vec![], None).unwrap();
    assert_eq!(agent.bound_session_id(), Some(current));
    assert!(Arc::ptr_eq(
        &thread,
        agent.sessions().current_thread().as_ref().unwrap()
    ));
}

#[tokio::test]
async fn rebind_before_install_fails() {
    let agent = MinimalAgent::new_empty_isolated();
    let sid = ThreadId::new();
    assert!(rebind_session(agent.sessions(), &agent, sid, vec![], None).is_err());
    assert!(agent.bound_session_id().is_none());
}

#[tokio::test]
async fn failed_thread_construction_keeps_current_thread_running() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let old = agent.sessions().current_thread().unwrap();
    assert!(agent.inner.cron_driver.lock().is_some());
    let result = rebind_session_with(
        agent.sessions(),
        &agent,
        ThreadId::new(),
        vec![],
        None,
        false,
        |_, _, _, _| anyhow::bail!("construction failed"),
        None,
    );
    assert!(result.is_err());
    assert!(!old.cancel_token().is_cancelled());
    assert!(Arc::ptr_eq(
        &old,
        agent.sessions().current_thread().as_ref().unwrap()
    ));
    assert!(agent.inner.cron_driver.lock().is_some());
}

#[tokio::test]
async fn rebind_preserves_cron_job_ids() {
    let agent = MinimalAgent::new_empty_isolated();
    *agent.inner.cron_scheduler.write() = Some(zhuye_stream::cron::CronScheduler::new(
        None,
        ThreadId::new(),
    ));
    agent.install_agent_thread().await;
    let job = agent
        .cron_scheduler()
        .expect("install 后 scheduler 已建")
        .create("* * * * *", "test prompt", None)
        .expect("schedule valid");
    let original_id = job.id;

    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    let job_kept = agent
        .cron_scheduler()
        .expect("rebind 后 scheduler 仍存在")
        .list()
        .into_iter()
        .any(|j| j.id == original_id);
    assert!(job_kept, "job id 必须在 rebind 后保留");
}

#[tokio::test]
async fn rebind_restores_initial_permission_mode() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(
        agent.sessions(),
        &agent,
        sid,
        vec![],
        Some(PermissionMode::Plan),
    )
    .unwrap();
    let thread = agent.sessions().current_thread().unwrap();
    assert_eq!(
        thread.config().permission_mode(),
        PermissionMode::Plan,
        "rebind 必须把 initial_mode 应用到新线程"
    );
    let sid2 = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid2, vec![], None).unwrap();
    let thread2 = agent.sessions().current_thread().unwrap();
    assert_eq!(
        thread2.config().permission_mode(),
        PermissionMode::Auto,
        "initial_mode 缺省时新线程落默认 Auto"
    );
}

#[tokio::test]
async fn rebind_demotes_old_thread_and_promotes_warm_thread() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let session_a = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_a, vec![], None).unwrap();
    let thread_a = agent.sessions().current_thread().unwrap();

    let session_b = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_b, vec![], None).unwrap();
    assert!(
        !thread_a.cancel_token().is_cancelled(),
        "切走不得 cancel 旧线程(会话级令牌 = Op::Shutdown)"
    );
    assert!(
        agent
            .sessions()
            .bg_state
            .lock()
            .threads
            .iter()
            .any(|(sid, t)| *sid == session_a && Arc::ptr_eq(t, &thread_a)),
        "旧线程必须入后台表"
    );
    assert!(
        !Arc::ptr_eq(
            &thread_a,
            agent.sessions().current_thread().as_ref().unwrap()
        ),
        "前台槽必须换到新会话线程"
    );

    rebind_session(agent.sessions(), &agent, session_a, vec![], None).unwrap();
    let foreground = agent.sessions().current_thread().unwrap();
    assert!(
        Arc::ptr_eq(&foreground, &thread_a),
        "promote 必须复用后台 warm 线程"
    );
    assert!(
        !agent
            .sessions()
            .bg_state
            .lock()
            .threads
            .iter()
            .any(|(sid, _)| *sid == session_a),
        "promote 后表项必须移除"
    );
    assert!(
        !agent
            .sessions()
            .bg_state
            .lock()
            .running
            .contains(&session_a),
        "promote 后 running 标记必须清除"
    );
}

#[tokio::test]
async fn promote_does_not_start_second_forwarder() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;

    let session_a = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_a, vec![], None).unwrap();
    let after_bind_a = agent.sessions().forwarder_count.load(Ordering::Relaxed);

    let session_b = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_b, vec![], None).unwrap();
    assert_eq!(
        agent.sessions().forwarder_count.load(Ordering::Relaxed),
        after_bind_a + 1,
        "换绑到新会话应为新线程起一个 forwarder"
    );

    rebind_session(agent.sessions(), &agent, session_a, vec![], None).unwrap();
    assert_eq!(
        agent.sessions().forwarder_count.load(Ordering::Relaxed),
        after_bind_a + 1,
        "promote 不得再起 forwarder(否则同一线程的事件被双发)"
    );
}

#[tokio::test]
async fn in_place_rebuild_cancels_old_thread() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    let old = agent.sessions().current_thread().unwrap();
    *agent.inner.pending_rebind_error.lock() = Some("probe".into());
    rebind_session(agent.sessions(), &agent, sid, vec![], None).unwrap();
    assert!(
        old.cancel_token().is_cancelled(),
        "原地重建必须 cancel 旧线程"
    );
    assert!(
        !agent
            .sessions()
            .bg_state
            .lock()
            .threads
            .iter()
            .any(|(s, _)| *s == sid),
        "原地重建不得把同会话线程降级后台"
    );
}

#[tokio::test]
async fn forced_rebind_prunes_idle_but_preserves_running_background_threads() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let session_idle = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_idle, vec![], None).unwrap();
    let thread_idle = agent.sessions().current_thread().unwrap();

    let session_running = ThreadId::new();
    rebind_session(agent.sessions(), &agent, session_running, vec![], None).unwrap();
    let thread_running = agent.sessions().current_thread().unwrap();
    agent
        .sessions()
        .bg_state
        .lock()
        .running
        .insert(session_running);

    rebind_session(agent.sessions(), &agent, ThreadId::new(), vec![], None).unwrap();
    assert_eq!(agent.sessions().bg_state.lock().threads.len(), 2);

    rebind_session_forced(
        agent.sessions(),
        &agent,
        agent.bound_session_id().unwrap(),
        vec![],
        None,
    )
    .unwrap();
    assert!(
        thread_idle.cancel_token().is_cancelled(),
        "空闲旧快照后台线程应被清理"
    );
    assert!(
        !thread_running.cancel_token().is_cancelled(),
        "活跃运行中的后台线程不得因强制重绑被无故取消"
    );
    assert!(
        agent
            .sessions()
            .bg_state
            .lock()
            .threads
            .iter()
            .any(|(s, _)| *s == session_running),
        "活跃后台线程应保留在后台表中"
    );
}

#[tokio::test]
async fn installed_placeholder_wires_plugin_forwarder_while_bound_session_mounts_plan_mode_gate() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).expect("rebind 不应失败");
    let thread = agent
        .sessions()
        .current_thread()
        .expect("rebind 后 thread 必须非空");
    assert!(
        thread
            .hook_engine()
            .hook_names()
            .iter()
            .any(|n| n == crate::state::plugin_hooks::FORWARDER_NAME),
        "会话线程必须挂载插件 hook 转发桥"
    );
    agent
        .wait_for_plugins(&thread)
        .await
        .expect("等待内置插件挂载不应失败");
    let hook_names: Vec<String> = agent
        .list_hooks()
        .expect("list_hooks 应可用")
        .into_iter()
        .map(|h| h.name)
        .collect();
    assert!(
        hook_names.iter().any(|n| n == "plan_mode_gate"),
        "绑定会话等待PlanModePlugin挂载后必须注册 plan_mode_gate,实得 {hook_names:?}"
    );
    assert!(
        thread.hook_engine().has_active_hook("plan_mode_gate"),
        "PlanModePlugin 挂载后线程级 HookEngine 必须同步激活 plan_mode_gate 以放行 Plan 模式切换"
    );
}

#[tokio::test]
async fn rebound_thread_registers_plan_mode_gate_unless_pure_profile() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.inner.cfg.write().plugins.profile = zhuye_protocol::PluginProfile::Pure;
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid, vec![], None).expect("rebind 不应失败");
    let thread = agent
        .sessions()
        .current_thread()
        .expect("rebind 后 thread 必须非空");
    agent
        .wait_for_plugins(&thread)
        .await
        .expect("Pure 预设下插件挂载不应失败");
    let hook_names: Vec<String> = agent
        .list_hooks()
        .expect("list_hooks 应可用")
        .into_iter()
        .map(|h| h.name)
        .collect();
    assert!(
        !hook_names.iter().any(|n| n == "plan_mode_gate"),
        "Pure 预设且未显式启用 plan-mode 时不应注册 plan_mode_gate,实得 {hook_names:?}"
    );
    assert!(
        !thread.hook_engine().has_active_hook("plan_mode_gate"),
        "Pure 预设下线程级 HookEngine 不得残留 plan_mode_gate 标记"
    );
}

#[tokio::test]
async fn installed_thread_registers_context_injection_hooks() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let thread = agent
        .sessions()
        .current_thread()
        .expect("install 后 thread 必须非空");
    let names = thread.hook_engine().hook_names();
    assert!(
        names.iter().any(|n| n == "env-context-inject"),
        "GUI 主线程必须注册 env-context-inject,实得 {names:?}"
    );
    assert!(
        names.iter().any(|n| n == "agents-md-inject"),
        "GUI 主线程必须注册 agents-md-inject(`[active] agents_md` 缺省开),实得 {names:?}"
    );
}

#[tokio::test]
async fn recovery_records_are_injected_only_for_new_threads() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let sid = ThreadId::new();
    // 一条 Started 阶段的工具执行记录 → 水合投影携带未决工具执行
    // (`SessionLedger::hydrate_from_records` 单源,与 bind 域同款)。
    let records = vec![zhuye_protocol::RolloutRecord::ToolExecution {
        session_id: sid,
        turn_id: zhuye_protocol::TurnId::new(),
        call_id: "call-1".into(),
        tool_name: "write".into(),
        phase: zhuye_protocol::ToolExecutionPhase::Started,
        is_error: None,
        at: chrono::Utc::now(),
    }];
    let hydrated = zhuye_core::SessionLedger::hydrate_from_records(sid, &records);
    rebind_session_with_recovery(agent.sessions(), &agent, sid, hydrated, None).unwrap();
    let thread = agent.sessions().current_thread().unwrap();
    assert_eq!(thread.config().recovered_tool_executions.lock().len(), 1);
    thread.config().recovered_tool_executions.lock().clear();
    // 同会话重复恢复走短路:不重复注入(引擎已消费的未决记录不得复活)。
    let hydrated_again = zhuye_core::SessionLedger::hydrate_from_records(sid, &records);
    rebind_session_with_recovery(agent.sessions(), &agent, sid, hydrated_again, None).unwrap();
    assert!(thread.config().recovered_tool_executions.lock().is_empty());
}

#[tokio::test]
async fn redemoted_active_session_is_protected_and_eviction_notifies_background_tx() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;
    let mut bg_rx = agent.subscribe_background();

    let sid_active = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid_active, vec![], None).unwrap();
    agent
        .sessions()
        .bg_state
        .lock()
        .active_turns
        .insert(sid_active);

    let sid_idle = ThreadId::new();
    rebind_session(agent.sessions(), &agent, sid_idle, vec![], None).unwrap();
    rebind_session(agent.sessions(), &agent, sid_active, vec![], None).unwrap();
    assert!(
        !agent
            .sessions()
            .bg_state
            .lock()
            .running
            .contains(&sid_active)
    );

    rebind_session(agent.sessions(), &agent, sid_idle, vec![], None).unwrap();
    assert!(
        agent
            .sessions()
            .bg_state
            .lock()
            .running
            .contains(&sid_active),
        "re-demote 必须恢复运行态保护标记"
    );
    for _ in 0..=MAX_BACKGROUND_THREADS {
        rebind_session(agent.sessions(), &agent, ThreadId::new(), vec![], None).unwrap();
    }

    assert!(
        agent.live_background_session_ids().contains(&sid_active),
        "活跃运行中的会话不得被空闲会话挤出"
    );
    let mut saw_shutdown = false;
    while let Ok((sid, ev)) = bg_rx.try_recv() {
        if sid != sid_active && matches!(ev.msg, zhuye_protocol::EventMsg::ShutdownComplete) {
            saw_shutdown = true;
            break;
        }
    }
    assert!(
        saw_shutdown,
        "被驱逐后台会话必须广播 ShutdownComplete 通知前端清理徽标"
    );
}
