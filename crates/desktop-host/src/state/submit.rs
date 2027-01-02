//! `submit` / `submit_op` / `interrupt` —— per-turn 提交流水。
//!
//! 提交流程:1) 拿 AgentThread handle;2) 构造 `Submission`;3) 投给
//! `agent_thread.submit(...)` 拿 `TurnHandle`;4) spawn 一个 forwarder
//! 把该 turn 的所有 event 推 session broadcast。
//!
//! 前端按 `event.id == submission.id` 过滤出属于本次 turn 的事件;
//! `submit_op` 自动生成 id,审批/effort/permission 这类 op 走相同的
//! 生命周期事件 fan-out。

use super::MinimalAgent;
use std::path::Path;
use std::sync::Arc;

fn current_thread(agent: &MinimalAgent) -> anyhow::Result<Arc<zhuye_core::AgentThread>> {
    agent
        .current_thread()
        .ok_or_else(|| anyhow::anyhow!("agent thread not installed yet; setup not complete"))
}

/// 等待 rebind 代数前进(与快照值不同即返回)。
/// sender 一侧 drop(app 关闭)同样视为已变更,解除等待。
async fn wait_for_rebind(rx: &mut tokio::sync::watch::Receiver<u64>, generation_at: u64) {
    loop {
        if *rx.borrow_and_update() != generation_at {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

fn ensure_current_thread(
    agent: &MinimalAgent,
    thread: &Arc<zhuye_core::AgentThread>,
) -> anyhow::Result<()> {
    if !agent
        .current_thread()
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, thread))
    {
        anyhow::bail!("session changed before submission; retry in the current session");
    }
    if thread.cancel_token().is_cancelled() || thread.submission_sender().is_closed() {
        anyhow::bail!("session thread is closed; rebind the session before submitting");
    }
    Ok(())
}

fn ensure_workspace_matches(
    thread_workspace: &Path,
    current_workspace: &Path,
    submitted_workspace: Option<&str>,
) -> anyhow::Result<()> {
    use crate::workspace::same_path;
    let submitted_mismatch = submitted_workspace
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .is_some_and(|path| !same_path(thread_workspace, Path::new(path)));
    if !same_path(thread_workspace, current_workspace) || submitted_mismatch {
        anyhow::bail!(
            "workspace changed since this session was bound; reopen the session or start a new chat"
        );
    }
    Ok(())
}

/// 提交 Submission → 拿 per-turn `TurnHandle` → spawn 转发到 broadcast。
///
/// 前端拿到的所有 per-turn event 都通过 session broadcast 派发,
/// 前端按 `event.id == submission.id` 过滤出属于本次 turn 的事件。
///
/// 投递前做插件 slash 命令展开(`/plugin:ns:name args` → 命令正文 +
/// `source_command` 标注;未命中透传,详见 `state/plugins.rs`)。
/// 在不持有会话切换锁的前提下等待当前线程插件就绪；期间若发生会话重绑则快速退出。
async fn wait_for_plugins_until_rebind(
    agent: &MinimalAgent,
    thread: &std::sync::Arc<zhuye_core::AgentThread>,
) -> anyhow::Result<()> {
    let mut generation_rx = agent.sessions().subscribe_rebind_generation();
    let generation_at_wait = *generation_rx.borrow();
    tokio::select! {
        result = agent.wait_for_plugins(thread) => {
            result
        }
        _ = wait_for_rebind(&mut generation_rx, generation_at_wait) => {
            anyhow::bail!("session changed before submission; retry in the current session");
        }
    }
}

pub async fn submit(
    agent: &MinimalAgent,
    submission: zhuye_protocol::Submission,
) -> anyhow::Result<()> {
    submit_inner(agent, submission, None).await
}

/// 提交回合并通过 per-turn `TurnHandle` 无损回传终态（绕过有损 `session_tx` 广播）。
pub(crate) async fn submit_and_observe_turn(
    agent: &MinimalAgent,
    submission: zhuye_protocol::Submission,
) -> anyhow::Result<tokio::sync::oneshot::Receiver<Result<(), String>>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    submit_inner(agent, submission, Some(tx)).await?;
    Ok(rx)
}

/// 归约回合完成状态与过程错误：仅 `Success` 且无错误视为成功。
pub(crate) fn turn_completion_result(
    status: zhuye_protocol::TurnStatus,
    failure: Option<String>,
) -> Result<(), String> {
    if status == zhuye_protocol::TurnStatus::Success {
        failure.map_or(Ok(()), Err)
    } else {
        Err(format!("autopilot turn ended with {status:?}"))
    }
}

async fn submit_inner(
    agent: &MinimalAgent,
    submission: zhuye_protocol::Submission,
    outcome_tx: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
) -> anyhow::Result<()> {
    // 0. 必须先 install_agent_thread。
    let thread = current_thread(agent)?;
    // 插件挂载可能耗时；等待时不占用会话切换锁，切换或关闭可取消等待。
    // v1.x 后台持续运行:换绑不再 cancel 旧线程,等待改由 rebind 代数
    // 显式解除 —— 会话切走时快速失败,不无限挂在可能卡死的挂载上。
    if matches!(submission.op, zhuye_protocol::Op::UserInput { .. }) {
        wait_for_plugins_until_rebind(agent, &thread).await?;
    }
    let _transition = agent.lock_session_transition().await;
    ensure_current_thread(agent, &thread)?;
    if matches!(submission.op, zhuye_protocol::Op::UserInput { .. }) {
        ensure_workspace_matches(
            &thread.config().current_workspace(),
            &agent.workspace(),
            submission.workspace.as_deref(),
        )?;
    }

    // 0.5 插件命令在当前线程挂载完成后展开。
    let submission = super::plugins::expand_submission(&agent.plugin_runtime(), submission).await?;

    // 0.6 OS 沙箱策略:按**后端**配置快照盖到本轮的 thread_settings。
    let submission = stamp_sandbox_policy(agent, submission);

    // 1. 拿 per-turn handle。
    let handle: zhuye_core::TurnHandle = thread.submit(submission.clone()).await;
    if matches!(submission.op, zhuye_protocol::Op::Shutdown) {
        // 在释放切换锁前标记关闭，阻止 Shutdown 排队后的提交被静默丢弃。
        thread.cancel_token().cancel();
    }

    // 2. spawn 转发:这个 turn 的所有 event 进 broadcast。带 bound sid ——
    //    流式 delta 只走 per-turn 通道(不走 session 扇出),线程若在本
    //    turn 途中被切走降级,后续事件靠它路由到后台通道(v1.x 后台持续运行)。
    let inner = agent.inner.clone();
    let sid = agent.bound_session_id();
    let sub_id = submission.id.clone();
    // 先登记再转发，避免会话广播把本回合 Error 再送一份。
    agent.sessions().note_host_submission(&sub_id);
    let is_user_turn = matches!(submission.op, zhuye_protocol::Op::UserInput { .. });
    agent.spawn_task(forward_turn_stream(
        inner,
        thread,
        sid,
        sub_id,
        is_user_turn,
        outcome_tx,
        handle,
    ));

    Ok(())
}

/// 消费单个 turn 的 per-turn 事件流并路由到作用域广播。
///
/// 普通回合在未收到终态即断流时补发合成终态；观测模式（autopilot）
/// 通过 `outcome_tx` 回传结果，不再额外合成事件。
async fn forward_turn_stream(
    inner: Arc<super::agent::MinimalAgentInner>,
    thread: Arc<zhuye_core::AgentThread>,
    sid: Option<zhuye_protocol::ThreadId>,
    sub_id: String,
    is_user_turn: bool,
    outcome_tx: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
    mut handle: zhuye_core::TurnHandle,
) {
    let mut failure: Option<String> = None;
    let mut outcome: Option<Result<(), String>> = None;
    let mut seen_terminal = false;
    let mut last_turn_id: Option<zhuye_protocol::TurnId> = None;
    while let Some(event) = handle.next().await {
        if let Some(tid) = event_turn_id(&event.msg) {
            last_turn_id = Some(tid);
        }
        if matches!(
            event.msg,
            zhuye_protocol::EventMsg::TurnComplete(_) | zhuye_protocol::EventMsg::TurnAborted(_)
        ) {
            seen_terminal = true;
        }
        if outcome_tx.is_some() && outcome.is_none() {
            match &event.msg {
                zhuye_protocol::EventMsg::TurnComplete(complete) => {
                    outcome = Some(turn_completion_result(complete.status, failure.take()));
                }
                zhuye_protocol::EventMsg::TurnAborted(_) => {
                    outcome = Some(Err("autopilot turn aborted".into()));
                }
                zhuye_protocol::EventMsg::Error(error)
                    if error.code == "ALL_CREDENTIALS_EXHAUSTED" =>
                {
                    outcome = Some(Err(error.message.clone()));
                }
                zhuye_protocol::EventMsg::Error(error) => {
                    failure = Some(error.message.clone());
                }
                _ => {}
            }
        }
        inner.sessions.route_event(&thread, sid, event);
    }
    if let Some(tx) = outcome_tx {
        let final_res = outcome.unwrap_or_else(|| {
            Err(failure.unwrap_or_else(|| "turn stream closed before completion".into()))
        });
        let _ = tx.send(final_res);
    } else if is_user_turn && !seen_terminal {
        // 普通回合未收到 TurnComplete/TurnAborted 即断流时补发合成终态，避免前端永久滞留 Streaming。
        let synth = synthesize_turn_stream_closed_event(&sub_id, last_turn_id);
        tracing::warn!(
            sub_id = %sub_id,
            turn_id = ?last_turn_id,
            "[zhuye-gui] turn stream closed before terminal event; synthesized closure"
        );
        inner.sessions.route_event(&thread, sid, synth);
    }
    tracing::debug!("[zhuye-gui] turn {} forwarder closed", sub_id);
}

fn event_turn_id(msg: &zhuye_protocol::EventMsg) -> Option<zhuye_protocol::TurnId> {
    match msg {
        zhuye_protocol::EventMsg::TurnStarted(e) => Some(e.turn_id),
        zhuye_protocol::EventMsg::TurnComplete(e) => Some(e.turn_id),
        zhuye_protocol::EventMsg::TurnAborted(e) => Some(e.turn_id),
        _ => None,
    }
}

fn synthesize_turn_stream_closed_event(
    sub_id: &str,
    turn_id: Option<zhuye_protocol::TurnId>,
) -> zhuye_protocol::Event {
    let message = "回合事件流在收到完成信号前意外关闭，请检查连接或重试".to_string();
    let msg = match turn_id {
        Some(tid) => zhuye_protocol::EventMsg::TurnAborted(zhuye_protocol::TurnAbortedEvent {
            turn_id: tid,
            reason: zhuye_protocol::AbortReason::Error {
                code: "turn_stream_closed".to_string(),
                message,
            },
        }),
        None => zhuye_protocol::EventMsg::Error(zhuye_protocol::ErrorEvent {
            code: "turn_stream_closed".to_string(),
            message,
            details: Some(serde_json::json!({ "recoverable": true })),
        }),
    };
    zhuye_protocol::Event::new(sub_id.to_string(), msg)
}

/// 在广播流上等待指定 `sub_id` 的回执；遇到 `RecvError::Lagged` 告警并继续等待直至超时或关闭。
pub(crate) async fn wait_session_event_for_id(
    rx: &mut tokio::sync::broadcast::Receiver<zhuye_protocol::Event>,
    sub_id: &str,
    deadline: tokio::time::Instant,
) -> anyhow::Result<zhuye_protocol::Event> {
    loop {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Err(_) => anyhow::bail!("timed out waiting for op reply"),
            Ok(Ok(ev)) if ev.id == sub_id => return Ok(ev),
            Ok(Ok(_)) => continue,
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped))) => {
                tracing::warn!(
                    sub_id,
                    dropped,
                    "[zhuye-gui] session broadcast lagged while waiting for op reply; continuing"
                );
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => {
                anyhow::bail!("session event stream closed");
            }
        }
    }
}

/// 投递控制类 `Op` 并等待首个匹配 `sub_id` 的回执事件。
///
/// 本地线程直接从无损 per-turn `TurnHandle` 摘取回执（同时照常转发至广播），
/// 远端前景会话则订阅广播并在 `Lagged` 时告警重试。
pub(crate) async fn submit_op_wait_event(
    agent: &MinimalAgent,
    op: zhuye_protocol::Op,
    timeout: std::time::Duration,
) -> anyhow::Result<zhuye_protocol::Event> {
    if let Some(sid) = super::remote::foreground_remote(agent) {
        let mut rx = agent.subscribe_session();
        let submission = zhuye_protocol::Submission::with_id(uuid::Uuid::new_v4().to_string(), op);
        let id = submission.id.clone();
        super::remote::submit_to_session(agent, &sid, submission).await?;
        let deadline = tokio::time::Instant::now() + timeout;
        return wait_session_event_for_id(&mut rx, &id, deadline).await;
    }
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    submit_op_with_wait(agent, op, false, Some(reply_tx)).await?;
    let deadline = tokio::time::Instant::now() + timeout;
    tokio::time::timeout_at(deadline, reply_rx)
        .await
        .map_err(|_| anyhow::anyhow!("timed out waiting for op reply"))?
        .map_err(|_| anyhow::anyhow!("session event stream closed before reply"))
}

/// 投递一个非 `UserInput` 的 `Op`(compact / rewind / approval / plan / effort /
/// permission / ask_user 等)。自动生成 submission id(EVENT_ID_NONE 级别的
/// 生命周期 op 不需要前端 pairing,但审批/ask_user 的 id 与 pending 事件 id 对齐)。
///
/// 供 `commands/mod.rs` 的 12 个 Op 命令统一调用。
pub async fn submit_op(agent: &MinimalAgent, op: zhuye_protocol::Op) -> anyhow::Result<String> {
    submit_op_with_wait(agent, op, false, None).await
}

/// 投递控制类 `Op` 并等待其在后端主循环执行完毕；若匹配 `sub_id` 返回 `Error` 事件则直接报错。
pub async fn submit_op_and_check_error(
    agent: &MinimalAgent,
    op: zhuye_protocol::Op,
) -> anyhow::Result<String> {
    if let Some(sid) = super::remote::foreground_remote(agent) {
        let submission = zhuye_protocol::Submission::with_id(uuid::Uuid::new_v4().to_string(), op);
        let id = submission.id.clone();
        super::remote::submit_to_session(agent, &sid, submission).await?;
        return Ok(id);
    }
    let thread = current_thread(agent)?;
    if matches!(
        op,
        zhuye_protocol::Op::EnterGoalMode { .. }
            | zhuye_protocol::Op::ExitGoalMode
            | zhuye_protocol::Op::PromptCommand { .. }
            | zhuye_protocol::Op::EnterPlanMode { .. }
            | zhuye_protocol::Op::ExitPlanMode
            | zhuye_protocol::Op::PlanApproval { .. }
            | zhuye_protocol::Op::SetPermissionMode { .. }
            | zhuye_protocol::Op::CyclePermissionMode
    ) {
        wait_for_plugins_until_rebind(agent, &thread).await?;
    }
    let transition = agent.lock_session_transition().await;
    ensure_current_thread(agent, &thread)?;
    let submission = zhuye_protocol::Submission::with_id(uuid::Uuid::new_v4().to_string(), op);
    let id = submission.id.clone();
    let mut handle = thread.submit(submission).await;
    drop(transition);
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<Option<String>>();
    let (inner, sid, sub_id) = (agent.inner.clone(), agent.bound_session_id(), id.clone());
    agent.spawn_task(async move {
        let mut op_error: Option<String> = None;
        while let Some(event) = handle.next().await {
            if event.id == sub_id
                && let zhuye_protocol::EventMsg::Error(ref err) = event.msg
            {
                op_error = Some(err.message.clone());
            }
            inner.sessions.route_event(&thread, sid, event);
        }
        let _ = done_tx.send(op_error);
        tracing::debug!("[zhuye-gui] op turn {} forwarder closed", sub_id);
    });
    if let Ok(Some(err_msg)) = done_rx.await {
        anyhow::bail!("{err_msg}");
    }
    Ok(id)
}

/// 投递控制类 `Op` 并等待其在后端主循环执行完毕且完成事件路由（用于回退、权限切换等需严格定序的步骤）。
pub async fn submit_op_and_wait(
    agent: &MinimalAgent,
    op: zhuye_protocol::Op,
) -> anyhow::Result<String> {
    submit_op_with_wait(agent, op, true, None).await
}

async fn submit_op_with_wait(
    agent: &MinimalAgent,
    op: zhuye_protocol::Op,
    wait: bool,
    mut reply_tx: Option<tokio::sync::oneshot::Sender<zhuye_protocol::Event>>,
) -> anyhow::Result<String> {
    if let Some(sid) = super::remote::foreground_remote(agent) {
        let submission = zhuye_protocol::Submission::with_id(uuid::Uuid::new_v4().to_string(), op);
        let id = submission.id.clone();
        super::remote::submit_to_session(agent, &sid, submission).await?;
        return Ok(id);
    }
    let thread = current_thread(agent)?;
    if matches!(
        op,
        zhuye_protocol::Op::EnterGoalMode { .. }
            | zhuye_protocol::Op::ExitGoalMode
            | zhuye_protocol::Op::PromptCommand { .. }
            | zhuye_protocol::Op::EnterPlanMode { .. }
            | zhuye_protocol::Op::ExitPlanMode
            | zhuye_protocol::Op::PlanApproval { .. }
            | zhuye_protocol::Op::SetPermissionMode { .. }
            | zhuye_protocol::Op::CyclePermissionMode
    ) {
        // Goal / Plan / SmartPrompt 控制面由内嵌运行时插件与 hook 接管，提交前必须等挂载就绪。
        wait_for_plugins_until_rebind(agent, &thread).await?;
    }
    let transition = agent.lock_session_transition().await;
    ensure_current_thread(agent, &thread)?;
    if matches!(op, zhuye_protocol::Op::Steer { .. }) {
        ensure_workspace_matches(
            &thread.config().current_workspace(),
            &agent.workspace(),
            None,
        )?;
    }
    let shutdown = matches!(op, zhuye_protocol::Op::Shutdown);
    let submission = zhuye_protocol::Submission::with_id(uuid::Uuid::new_v4().to_string(), op);
    let id = submission.id.clone();
    let mut handle = thread.submit(submission).await;
    drop(transition);
    if shutdown {
        thread.cancel_token().cancel();
    }
    let (done_tx, done_rx) = wait.then(tokio::sync::oneshot::channel::<()>).unzip();
    let (inner, sid, sub_id) = (agent.inner.clone(), agent.bound_session_id(), id.clone());
    agent.spawn_task(async move {
        while let Some(event) = handle.next().await {
            if event.id == sub_id
                && let Some(tx) = reply_tx.take()
            {
                let _ = tx.send(event.clone());
            }
            inner.sessions.route_event(&thread, sid, event);
        }
        if let Some(tx) = done_tx {
            let _ = tx.send(());
        }
        tracing::debug!("[zhuye-gui] op turn {} forwarder closed", sub_id);
    });
    if let Some(rx) = done_rx {
        let _ = rx.await;
    }
    Ok(id)
}

/// 把当前生效的 OS 沙箱策略盖到本轮的 `thread_settings` 上。
///
/// 核心在 `submission_loop` 里把 `thread_settings.sandbox_policy` 映射成
/// `ToolContext.os_sandbox`（`OsSandbox` = 开 OS 层，其余 = 关 OS 层），
/// 前台 `BashTool` 与后台 bash 两条路径都读它 —— 比改进程 env 干净
/// （Rust 2024 下 `std::env::set_var` 是 `unsafe`，多线程进程里改 env
/// 有 UB 风险），且天然按轮生效、配置改动下一轮即生效。
///
/// 桌面端**无条件覆盖**客户端传来的 `sandbox_policy`：沙箱是安全设置，
/// 事实源只能是后端的配置快照，不能由客户端决定。
///
/// 仅 `Op::UserInput` 会真正执行工具，其余 op 不带 `thread_settings`，
/// 保持原样。
fn stamp_sandbox_policy(
    agent: &MinimalAgent,
    submission: zhuye_protocol::Submission,
) -> zhuye_protocol::Submission {
    // load/save 两条路径都已把 os_level 归一成 Some(有效值);
    // unwrap_or(true) 兜底 = 核心基线(默认要求 OS sandbox)。
    let (cfg_os_level, protect_git) =
        agent.read_cfg(|c| (c.sandbox.os_level.unwrap_or(true), c.sandbox.protect_git));
    let enabled = super::sandbox::effective_os_sandbox_enabled(cfg_os_level);
    let pinned = agent.effective_pinned_approval_policy(agent.bound_session_id());
    stamp_sandbox_policy_inner(enabled, pinned, protect_git, submission)
}

/// 纯函数版:给定生效开关,盖上对应的协议策略。
#[cfg(test)]
fn stamp_sandbox_policy_with(
    enabled: bool,
    submission: zhuye_protocol::Submission,
) -> zhuye_protocol::Submission {
    stamp_sandbox_policy_inner(enabled, None, None, submission)
}

fn stamp_sandbox_policy_inner(
    enabled: bool,
    pinned_approval: Option<zhuye_protocol::ApprovalPolicy>,
    protect_git: Option<bool>,
    mut submission: zhuye_protocol::Submission,
) -> zhuye_protocol::Submission {
    if let zhuye_protocol::Op::UserInput {
        thread_settings, ..
    } = &mut submission.op
    {
        let effective_approval = thread_settings.approval_policy.or(pinned_approval);
        let policy = crate::domain::sandbox::sandbox_policy_for_turn(
            enabled,
            effective_approval,
            protect_git,
        );
        thread_settings.sandbox_policy = Some(policy);
    }
    submission
}

/// 中断当前 turn —— 调用 AgentThread 的 cancel token。
/// CancellationToken 的 cancel 是幂等的,重复调用安全。
/// 中断**当前回合**(不是整个会话)。
///
/// ⚠️ 此前直接取消**会话级** cancel token —— 那是 `Op::Shutdown` 的语义:
/// 会话令牌是所有回合令牌的**父**,取消它会级联取消在飞回合,但**会话
/// 也就此报废** —— 之后每一次提交都会被立刻取消(回合令牌是
/// `cancel.child_token()`,父已取消 → 子一出生就是取消态)。
///
/// 后果实测(L6 实模型演练层):一次中断之后,同一进程里的后续回合**全部
/// 立刻死掉**。
///
/// 正确做法是提交 `Op::Interrupt` —— 核心按**回合**粒度取消在飞回合的
/// 令牌(`active_turns` 表),会话本身不受影响。
pub async fn interrupt(agent: &MinimalAgent) -> anyhow::Result<String> {
    submit_op(agent, zhuye_protocol::Op::Interrupt { child_id: None }).await
}

#[cfg(test)]
#[path = "submit_tests.rs"]
mod tests;
