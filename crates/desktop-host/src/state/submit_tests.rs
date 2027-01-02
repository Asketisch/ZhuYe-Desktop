//! `state/submit.rs` 单元测试（按 500 行预算外置）。

use super::*;
use crate::state::{MinimalAgent, ScopedSessionEvent};
use zhuye_protocol::{Op, Submission, ThreadSettingsOverrides};

/// UserInput 的 submission,带空 thread_settings。
fn user_input_submission() -> Submission {
    Submission::with_id(
        "s1",
        Op::UserInput {
            items: vec![],
            thread_settings: ThreadSettingsOverrides::default(),
        },
    )
}

#[test]
fn workspace_mismatch_rejects_stale_or_inconsistent_submissions() {
    use std::path::Path;
    let original = Path::new("/project/one");
    let other = Path::new("/project/two");
    assert!(ensure_workspace_matches(original, original, Some("/project/one")).is_ok());
    assert!(ensure_workspace_matches(original, original, Some("")).is_ok());
    assert!(ensure_workspace_matches(original, other, None).is_err());
    assert!(ensure_workspace_matches(original, original, Some("/project/two")).is_err());
}

#[tokio::test]
async fn queued_submissions_reject_a_replaced_thread() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.install_agent_thread().await;
    let transition = agent.lock_session_transition().await;

    let user = submit(&agent, user_input_submission());
    let op = submit_op(&agent, Op::Compact { instructions: None });
    tokio::pin!(user, op);
    assert!(futures::poll!(&mut user).is_pending());
    assert!(futures::poll!(&mut op).is_pending());

    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    drop(transition);
    assert!(
        user.await
            .unwrap_err()
            .to_string()
            .contains("session changed")
    );
    assert!(
        op.await
            .unwrap_err()
            .to_string()
            .contains("session changed")
    );
}

#[tokio::test]
async fn pending_plugin_mount_does_not_block_session_switch() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.install_agent_thread().await;
    let mount = agent.inner.plugin_mount_lock.lock().await;
    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    let pending = submit(&agent, user_input_submission());
    tokio::pin!(pending);
    assert!(futures::poll!(&mut pending).is_pending());
    let transition = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        agent.lock_session_transition(),
    )
    .await
    .expect("plugin wait must not hold the transition lock");
    agent
        .sessions()
        .rebind(&agent, zhuye_protocol::ThreadId::new(), vec![], None)
        .unwrap();
    drop(transition);
    let error = tokio::time::timeout(std::time::Duration::from_secs(2), pending)
        .await
        .unwrap()
        .unwrap_err();
    // v1.x 后台持续运行:换绑不再 cancel 旧线程,挂起的提交改由
    // `ensure_current_thread` 快速失败("session changed");旧文案
    // ("session closed" / "plugin mount ended")仍兼容。
    let message = error.to_string();
    assert!(
        message.contains("session changed")
            || message.contains("session closed")
            || message.contains("plugin mount ended"),
        "挂起提交必须快速失败,实得: {message}"
    );
    drop(mount);
}

#[tokio::test]
async fn closed_thread_rejects_submissions_and_can_be_rebound() {
    let agent = MinimalAgent::new_empty();
    *agent.inner.cfg.write() = zhuye_config::ZhuyeConfig::default();
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let old = current_thread(&agent).unwrap();
    submit_op(&agent, Op::Shutdown).await.unwrap();
    assert!(old.cancel_token().is_cancelled());
    assert!(submit(&agent, user_input_submission()).await.is_err());
    assert!(
        submit_op(&agent, Op::Compact { instructions: None })
            .await
            .is_err()
    );
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let current = current_thread(&agent).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&old, &current));
    assert!(!current.cancel_token().is_cancelled());
}

/// 取 submission 上的 sandbox_policy。
fn policy_of(sub: &Submission) -> Option<zhuye_protocol::SandboxPolicy> {
    match &sub.op {
        Op::UserInput {
            thread_settings, ..
        } => thread_settings.sandbox_policy,
        _ => None,
    }
}

/// 沙箱开启 → 每轮下发 `OsSandbox`(核心映射为 `ctx.os_sandbox = Some(true)`)。
#[test]
fn stamps_os_sandbox_policy_when_enabled() {
    let sub = stamp_sandbox_policy_with(true, user_input_submission());
    assert_eq!(
        policy_of(&sub),
        Some(zhuye_protocol::SandboxPolicy::OsSandbox)
    );
}

/// 沙箱关闭 → 每轮下发 `WorkspaceOnly`(核心映射为 `ctx.os_sandbox = Some(false)`)。
#[test]
fn stamps_workspace_only_policy_when_disabled() {
    let sub = stamp_sandbox_policy_with(false, user_input_submission());
    assert_eq!(
        policy_of(&sub),
        Some(zhuye_protocol::SandboxPolicy::WorkspaceOnly)
    );
}

/// 客户端传来的 `sandbox_policy` 必须被**无条件覆盖** —— 沙箱是安全设置,
/// 事实源只能是后端配置快照,不能由客户端决定。
#[test]
fn overrides_client_supplied_policy() {
    let sub = Submission::with_id(
        "s1",
        Op::UserInput {
            items: vec![],
            thread_settings: ThreadSettingsOverrides {
                sandbox_policy: Some(zhuye_protocol::SandboxPolicy::FullAccess),
                ..Default::default()
            },
        },
    );
    let stamped = stamp_sandbox_policy_with(true, sub);
    assert_eq!(
        policy_of(&stamped),
        Some(zhuye_protocol::SandboxPolicy::OsSandbox),
        "客户端指定的策略必须被后端配置覆盖"
    );
}

#[test]
fn stamping_sandbox_preserves_independent_approval_policy() {
    // 用 FullAccess 验证「stamping 只动 sandbox、不碰 approval」——
    // 该变体随 submodule 7196d3c5(审批策略分离)入库,顺带锁定
    // 新变体的 stamping 通路。
    let sub = Submission::with_id(
        "s1",
        Op::UserInput {
            items: vec![],
            thread_settings: ThreadSettingsOverrides {
                approval_policy: Some(zhuye_protocol::ApprovalPolicy::FullAccess),
                ..Default::default()
            },
        },
    );
    let stamped = stamp_sandbox_policy_with(true, sub);
    let Op::UserInput {
        thread_settings, ..
    } = stamped.op
    else {
        panic!("expected user input")
    };
    assert_eq!(
        thread_settings.approval_policy,
        Some(zhuye_protocol::ApprovalPolicy::FullAccess)
    );
    assert_eq!(
        thread_settings.sandbox_policy,
        Some(zhuye_protocol::SandboxPolicy::FullAccess),
        "FullAccess 回合在未锁定 protect_git 时应自动盖章为 SandboxPolicy::FullAccess 以支持 git push 等认证链路"
    );

    // 若配置显式锁定 [sandbox].protect_git = Some(true)，仍维持 OsSandbox。
    let locked = stamp_sandbox_policy_inner(
        true,
        Some(zhuye_protocol::ApprovalPolicy::FullAccess),
        Some(true),
        user_input_submission(),
    );
    assert_eq!(
        policy_of(&locked),
        Some(zhuye_protocol::SandboxPolicy::OsSandbox)
    );
}

/// 非 UserInput 的 op 不带 thread_settings —— 原样透传。
#[test]
fn non_user_input_ops_are_untouched() {
    let sub = Submission::with_id("s1", Op::Compact { instructions: None });
    let stamped = stamp_sandbox_policy_with(false, sub);
    assert!(matches!(stamped.op, Op::Compact { .. }));
}

/// submit_op 在未 install 时必须返回 Err(instead of panic)。
/// 这是 AGENTS.md「修复根因，而非打补丁」的体现:
/// commands 层依赖此错误路径,前端会展示为 toast。
#[tokio::test]
async fn submit_op_returns_err_when_not_installed() {
    let agent = MinimalAgent::new_empty();
    let result = agent
        .submit_op(zhuye_protocol::Op::Compact { instructions: None })
        .await;
    assert!(
        result.is_err(),
        "submit_op before install must error, got: {result:?}"
    );
    let err_msg = format!("{}", result.unwrap_err());
    assert!(
        err_msg.contains("not installed") || err_msg.contains("setup"),
        "error message must explain root cause: {err_msg}"
    );
}

/// 刚完成 rebind 时立即调用 `prompt_command` 必须自动等待 `smart-prompt` 插件异步挂载完成，
/// 不得抢跑在 `bootstrap_plugins_v2` 之前触发 `plugin_disabled` 误报。
#[tokio::test]
async fn prompt_command_after_rebind_waits_for_smart_prompt_mount() {
    let agent = MinimalAgent::new_empty_isolated();
    agent.install_agent_thread().await;

    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let mut rx = agent.subscribe_session();

    crate::services::prompts::prompt_command(
        &agent,
        zhuye_protocol::PromptAction::Select {
            selection: Some(zhuye_protocol::PromptSelection::Auto),
        },
    )
    .await
    .expect("绑定后紧接调用 prompt_command 不得返回 Err");

    let mut saw_switched = false;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(ev)) => match ev.msg {
                zhuye_protocol::EventMsg::PromptSwitched(ps) => {
                    assert_eq!(ps.selection, zhuye_protocol::PromptSelection::Auto);
                    saw_switched = true;
                    break;
                }
                zhuye_protocol::EventMsg::Error(e) if e.code == "plugin_disabled" => {
                    panic!("smart-prompt 默认开启且绑定等待就绪后不应报 plugin_disabled: {e:?}");
                }
                _ => {}
            },
            _ => break,
        }
    }
    assert!(
        saw_switched,
        "应收到 SmartPromptOpHandler 回传的 PromptSwitched"
    );
}

#[tokio::test]
async fn wait_session_event_for_id_continues_after_lag() {
    use zhuye_protocol::{Event, EventMsg};
    let (tx, mut rx) = tokio::sync::broadcast::channel::<Event>(2);
    // 先灌满超过容量的噪声事件，使接收端下一次 recv() 触发 RecvError::Lagged。
    for i in 0..4 {
        let _ = tx.send(Event::new(format!("noise-{i}"), EventMsg::ShutdownComplete));
    }
    let _ = tx.send(Event::new("target-id", EventMsg::ShutdownComplete));
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    let ev = wait_session_event_for_id(&mut rx, "target-id", deadline)
        .await
        .expect("遇到 Lagged 不得误判为流关闭");
    assert_eq!(ev.id, "target-id");

    // 通道真正关闭时必须报错。
    drop(tx);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
    let err = wait_session_event_for_id(&mut rx, "missing-id", deadline)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("closed"));
}

#[test]
fn synthesize_turn_stream_closed_emits_aborted_with_turn_id_or_error_without() {
    use zhuye_protocol::{AbortReason, EventMsg, TurnId};
    let tid = TurnId::new();
    let ev = synthesize_turn_stream_closed_event("sub-1", Some(tid));
    assert_eq!(ev.id, "sub-1");
    match ev.msg {
        EventMsg::TurnAborted(aborted) => {
            assert_eq!(aborted.turn_id, tid);
            assert!(matches!(
                aborted.reason,
                AbortReason::Error { ref code, .. } if code == "turn_stream_closed"
            ));
        }
        other => panic!("expected TurnAborted, got {other:?}"),
    }

    let ev_no_tid = synthesize_turn_stream_closed_event("sub-2", None);
    match ev_no_tid.msg {
        EventMsg::Error(err) => {
            assert_eq!(err.code, "turn_stream_closed");
            assert_eq!(
                err.details
                    .as_ref()
                    .and_then(|d| d.get("recoverable"))
                    .and_then(|v| v.as_bool()),
                Some(true)
            );
        }
        other => panic!("expected Error, got {other:?}"),
    }
}

async fn forwarder_fixture() -> (
    MinimalAgent,
    zhuye_protocol::ThreadId,
    Arc<zhuye_core::AgentThread>,
    tokio::sync::broadcast::Receiver<ScopedSessionEvent>,
) {
    let agent = MinimalAgent::new_empty_isolated();
    agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
    agent.install_agent_thread().await;
    let sid = zhuye_protocol::ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    let thread = current_thread(&agent).unwrap();
    let rx = agent.subscribe_scoped_events();
    (agent, sid, thread, rx)
}

fn drain_scoped(
    rx: &mut tokio::sync::broadcast::Receiver<ScopedSessionEvent>,
) -> Vec<zhuye_protocol::Event> {
    let mut events = Vec::new();
    while let Ok(item) = rx.try_recv() {
        events.push(item.event);
    }
    events
}

#[tokio::test]
async fn forwarder_emits_aborted_with_turn_id_when_stream_closes_after_started() {
    use zhuye_protocol::{AbortReason, Event, EventMsg, TurnId};
    let (agent, sid, thread, mut rx) = forwarder_fixture().await;
    let (tx, channel) = tokio::sync::mpsc::channel(4);
    let tid = TurnId::new();
    tx.send(Event::new(
        "sub-close-1",
        EventMsg::TurnStarted(zhuye_protocol::event_msg::TurnStartedEvent {
            turn_id: tid,
            user_message_id: None,
        }),
    ))
    .await
    .unwrap();
    drop(tx);
    let handle = zhuye_core::TurnHandle::from_receiver_for_test(channel);
    forward_turn_stream(
        agent.inner.clone(),
        thread,
        Some(sid),
        "sub-close-1".into(),
        true,
        None,
        handle,
    )
    .await;
    let events = drain_scoped(&mut rx);
    let closed: Vec<_> = events
        .iter()
        .filter(|event| event.id == "sub-close-1")
        .collect();
    assert_eq!(closed.len(), 2, "应恰好收到开始事件与合成终态");
    assert!(matches!(closed[0].msg, EventMsg::TurnStarted(_)));
    match &closed[1].msg {
        EventMsg::TurnAborted(aborted) => {
            assert_eq!(aborted.turn_id, tid);
            assert!(matches!(
                aborted.reason,
                AbortReason::Error { ref code, .. } if code == "turn_stream_closed"
            ));
        }
        other => panic!("expected TurnAborted, got {other:?}"),
    }
}

#[tokio::test]
async fn forwarder_emits_error_without_turn_id_when_stream_closes_immediately() {
    use zhuye_protocol::EventMsg;
    let (agent, sid, thread, mut rx) = forwarder_fixture().await;
    let (tx, channel) = tokio::sync::mpsc::channel::<zhuye_protocol::Event>(2);
    drop(tx);
    let handle = zhuye_core::TurnHandle::from_receiver_for_test(channel);
    forward_turn_stream(
        agent.inner.clone(),
        thread,
        Some(sid),
        "sub-close-2".into(),
        true,
        None,
        handle,
    )
    .await;
    let events = drain_scoped(&mut rx);
    let closed: Vec<_> = events
        .iter()
        .filter(|event| event.id == "sub-close-2")
        .collect();
    assert_eq!(closed.len(), 1, "未启动即断流只应合成一条错误事件");
    match &closed[0].msg {
        EventMsg::Error(error) => {
            assert_eq!(error.code, "turn_stream_closed");
            let recoverable = error
                .details
                .as_ref()
                .and_then(|details| details.get("recoverable"))
                .and_then(|value| value.as_bool());
            assert_eq!(recoverable, Some(true));
        }
        other => panic!("expected Error, got {other:?}"),
    }
}

#[tokio::test]
async fn forwarder_does_not_synthesize_after_terminal_event() {
    use zhuye_protocol::{Event, EventMsg, TurnId};
    let (agent, sid, thread, mut rx) = forwarder_fixture().await;
    let (tx, channel) = tokio::sync::mpsc::channel(4);
    let tid = TurnId::new();
    tx.send(Event::new(
        "sub-close-3",
        EventMsg::TurnStarted(zhuye_protocol::event_msg::TurnStartedEvent {
            turn_id: tid,
            user_message_id: None,
        }),
    ))
    .await
    .unwrap();
    tx.send(Event::new(
        "sub-close-3",
        EventMsg::TurnComplete(zhuye_protocol::event_msg::TurnCompleteEvent {
            turn_id: tid,
            usage: Default::default(),
            status: zhuye_protocol::event_msg::TurnStatus::Success,
            has_pending_continuation: false,
        }),
    ))
    .await
    .unwrap();
    drop(tx);
    let handle = zhuye_core::TurnHandle::from_receiver_for_test(channel);
    forward_turn_stream(
        agent.inner.clone(),
        thread,
        Some(sid),
        "sub-close-3".into(),
        true,
        None,
        handle,
    )
    .await;
    let events = drain_scoped(&mut rx);
    let closed: Vec<_> = events
        .iter()
        .filter(|event| event.id == "sub-close-3")
        .collect();
    assert_eq!(closed.len(), 2, "已收尾回合不得再补发合成终态");
    assert!(
        closed
            .iter()
            .any(|event| matches!(event.msg, zhuye_protocol::EventMsg::TurnComplete(_)))
    );
    assert!(
        !closed
            .iter()
            .any(|event| matches!(event.msg, zhuye_protocol::EventMsg::TurnAborted(_)))
    );
}

#[tokio::test]
async fn forwarder_reports_outcome_without_synthesizing_on_stream_close() {
    use zhuye_protocol::{Event, EventMsg, TurnId};
    let (agent, sid, thread, mut rx) = forwarder_fixture().await;
    let (tx, channel) = tokio::sync::mpsc::channel(4);
    let (outcome_tx, outcome_rx) = tokio::sync::oneshot::channel();
    let tid = TurnId::new();
    tx.send(Event::new(
        "sub-close-4",
        EventMsg::TurnStarted(zhuye_protocol::event_msg::TurnStartedEvent {
            turn_id: tid,
            user_message_id: None,
        }),
    ))
    .await
    .unwrap();
    drop(tx);
    let handle = zhuye_core::TurnHandle::from_receiver_for_test(channel);
    forward_turn_stream(
        agent.inner.clone(),
        thread,
        Some(sid),
        "sub-close-4".into(),
        true,
        Some(outcome_tx),
        handle,
    )
    .await;
    let result = outcome_rx.await.unwrap();
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("turn stream closed"));
    let events = drain_scoped(&mut rx);
    let closed: Vec<_> = events
        .iter()
        .filter(|event| event.id == "sub-close-4")
        .collect();
    assert_eq!(closed.len(), 1, "观测模式只回传结果，不额外合成事件");
    assert!(matches!(closed[0].msg, EventMsg::TurnStarted(_)));
}
