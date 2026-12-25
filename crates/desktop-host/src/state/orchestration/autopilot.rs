//! 桌面端 Autopilot 装配层。
//!
//! 到期判定、占位、提交与历史状态由 `zhuye-stream::autopilot` 提供；
//! 这里只把驱动接到当前 `AgentThread`，并把回合终态回填到共享历史。

use std::time::Duration;

use tokio_util::sync::CancellationToken;
use zhuye_protocol::{EventMsg, Op, SideChannelEvent, Submission};

use crate::state::MinimalAgent;
use fs2::FileExt;
use zhuye_stream::autopilot::AutopilotRunStatus;

const DEFAULT_TICK_SECS: u64 = 30;
const SIDE_CHANNEL_START_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_AUTOPILOT_RUN_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// 一个数据目录只允许一个桌面进程驱动 Autopilot。
/// 获取系统锁后才能把前任进程遗留的运行标记为中断；重绑定沿用租约。
fn ensure_driver_lease(agent: &MinimalAgent) -> std::io::Result<bool> {
    let mut lease = agent.inner.autopilot_lease.lock();
    if lease.is_some() {
        return Ok(true);
    }
    let path = agent.inner.host_workspace.autopilot_lock_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    if let Err(error) = file.try_lock_exclusive() {
        if error.kind() == std::io::ErrorKind::WouldBlock {
            return Ok(false);
        }
        return Err(error);
    }
    while agent.autopilot_manager().finalize_run_by_status(
        AutopilotRunStatus::InProgress,
        AutopilotRunStatus::Failed,
        Some("autopilot interrupted by application shutdown".into()),
    )? {}
    *lease = Some(file);
    Ok(true)
}

pub struct AutopilotDriverHandle {
    cancel: CancellationToken,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl AutopilotDriverHandle {
    pub fn stop(&mut self) {
        self.cancel.cancel();
        for task in self.tasks.drain(..) {
            task.abort();
        }
    }
}

/// Start the selected agent in an engine-owned side channel and return its id.
async fn start_selected_side_channel(
    agent: &MinimalAgent,
    agent_name: &str,
    prompt: &str,
) -> Result<String, String> {
    let event = crate::state::submit::submit_op_wait_event(
        agent,
        Op::StartSideChannel {
            agent: agent_name.to_string(),
            prompt: prompt.to_string(),
        },
        SIDE_CHANNEL_START_TIMEOUT,
    )
    .await
    .map_err(|error| format!("autopilot side-channel failed: {error:#}"))?;
    match event.msg {
        EventMsg::SideChannelStarted(SideChannelEvent::Started { id, .. }) => Ok(id),
        EventMsg::SideChannelFinished(SideChannelEvent::Error { message, .. }) => {
            Err(format!("autopilot side-channel failed to start: {message}"))
        }
        other => Err(format!(
            "unexpected autopilot side-channel reply: {other:?}"
        )),
    }
}

fn tick_secs() -> u64 {
    std::env::var("ZHUYE_AUTOPILOT_TICK_SECS")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(DEFAULT_TICK_SECS, |secs: u64| secs.clamp(1, 3600))
}

/// 将权威 `SideChannelInfo` 快照映射为终态结果；仍为 `running` 时返回 `None` 继续等待。
fn side_channel_terminal_from_info(
    info: Option<&zhuye_core::side_channel::SideChannelInfo>,
) -> Option<Result<(), String>> {
    match info.map(|i| i.status.as_str()) {
        Some("done") => Some(Ok(())),
        Some("cancelled") => Some(Err("autopilot side-channel cancelled".into())),
        Some("error") => Some(Err("autopilot side-channel failed".into())),
        Some("running") => None,
        Some(other) => Some(Err(format!(
            "autopilot side-channel unexpected status: {other}"
        ))),
        None => Some(Err("autopilot side-channel disappeared".into())),
    }
}

/// 等待旁路任务终态；遇到广播 `Lagged` 时立即回查注册表权威状态，防止终态事件丢失导致永久挂死。
async fn wait_side_channel_terminal(
    registry: &zhuye_core::side_channel::SideChannelRegistry,
    side_id: &str,
    events: &mut tokio::sync::broadcast::Receiver<zhuye_core::side_channel::SideChannelEvent>,
    cancel: &CancellationToken,
) -> Result<(), String> {
    use zhuye_core::side_channel::SideChannelEvent as SideEvent;
    if let Some(done) = side_channel_terminal_from_info(registry.get(side_id).as_ref()) {
        return done;
    }
    loop {
        let event = tokio::select! {
            _ = cancel.cancelled() => {
                return Err("autopilot driver stopped".into());
            }
            received = events.recv() => received,
        };
        match event {
            Ok(SideEvent::Done { id, .. }) if id == side_id => return Ok(()),
            Ok(SideEvent::Cancelled { id, .. }) if id == side_id => {
                return Err("autopilot side-channel cancelled".into());
            }
            Ok(SideEvent::Error { id, message, .. }) if id == side_id => return Err(message),
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                tracing::warn!(
                    side_id,
                    dropped,
                    "autopilot side-channel broadcast lagged; checking authoritative status"
                );
                if let Some(done) = side_channel_terminal_from_info(registry.get(side_id).as_ref())
                {
                    return done;
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                return side_channel_terminal_from_info(registry.get(side_id).as_ref())
                    .unwrap_or_else(|| Err("autopilot side-channel events unavailable".into()));
            }
        }
    }
}

async fn run_reserved(
    agent: MinimalAgent,
    config: zhuye_stream::autopilot::AutopilotConfig,
    run_id: String,
    cancel: CancellationToken,
) {
    let deadline = tokio::time::Instant::now() + MAX_AUTOPILOT_RUN_TIMEOUT;
    let result: Result<(), String> = if let Some(name) =
        config.agent.filter(|name| !name.trim().is_empty())
    {
        let registry = agent.side_channel_registry();
        let mut events = registry.subscribe_events();
        match start_selected_side_channel(&agent, &name, &config.task_template).await {
            Ok(side_id) => {
                tokio::select! {
                    _ = tokio::time::sleep_until(deadline) => {
                        Err("autopilot side-channel timed out".into())
                    }
                    outcome = wait_side_channel_terminal(&registry, &side_id, &mut events, &cancel) => outcome,
                }
            }
            Err(error) => Err(error),
        }
    } else {
        let submission = Submission::user_input(config.task_template);
        match crate::state::submit::submit_and_observe_turn(&agent, submission).await {
            Err(error) => Err(format!("autopilot submission failed: {error:#}")),
            Ok(outcome_rx) => {
                tokio::select! {
                    _ = cancel.cancelled() => Err("autopilot driver stopped".into()),
                    _ = tokio::time::sleep_until(deadline) => {
                        Err("autopilot turn timed out".into())
                    }
                    received = outcome_rx => received.unwrap_or_else(|_| {
                        Err("autopilot turn observer closed before completion".into())
                    }),
                }
            }
        }
    };
    let (status, error) = match result {
        Ok(()) => (AutopilotRunStatus::Success, None),
        Err(error) => (AutopilotRunStatus::Failed, Some(error)),
    };
    if let Err(error) = agent
        .autopilot_manager()
        .finalize_run(&run_id, status, error)
    {
        tracing::error!(%error, %run_id, "failed to finalize autopilot run");
    }
}

pub fn spawn_autopilot_driver(agent: &MinimalAgent) -> AutopilotDriverHandle {
    let cancel = CancellationToken::new();
    let tick = Duration::from_secs(tick_secs());
    let fire_agent = agent.clone();
    let fire_cancel = cancel.clone();
    let task = tokio::spawn(async move {
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + tick, tick);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = fire_cancel.cancelled() => return,
                _ = interval.tick() => {}
            }
            match ensure_driver_lease(&fire_agent) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    tracing::warn!(%error, "autopilot driver lease unavailable");
                    continue;
                }
            }
            match fire_agent.autopilot_manager().reserve_due_run() {
                Ok(Some((config, run))) if run.status == AutopilotRunStatus::InProgress => {
                    let run_agent = fire_agent.clone();
                    tokio::spawn(run_reserved(run_agent, config, run.id, fire_cancel.clone()));
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "autopilot tick failed"),
            }
        }
    });
    AutopilotDriverHandle {
        cancel,
        tasks: vec![task],
    }
}

#[cfg(test)]
mod tests {
    use super::{side_channel_terminal_from_info, wait_side_channel_terminal};
    use crate::state::submit::turn_completion_result;
    use tokio_util::sync::CancellationToken;
    use zhuye_core::side_channel::{SideChannelRegistry, SideChannelStatus};
    use zhuye_protocol::TurnStatus;

    #[test]
    fn only_successful_turns_without_errors_complete_successfully() {
        assert_eq!(turn_completion_result(TurnStatus::Success, None), Ok(()));
        assert_eq!(
            turn_completion_result(TurnStatus::Success, Some("provider failed".into())),
            Err("provider failed".into())
        );
        for status in [
            TurnStatus::MaxIterations,
            TurnStatus::Stopped,
            TurnStatus::TokenBudgetExceeded,
        ] {
            assert!(turn_completion_result(status, None).is_err());
        }
    }

    #[tokio::test]
    async fn side_channel_wait_recovers_terminal_state_after_lag() {
        let registry = SideChannelRegistry::with_capacity(1);
        let (target_id, _cancel) = registry.start("explorer".into(), "task".into());
        let mut rx = registry.subscribe_events();
        // 先结束目标通道，再灌入足够事件顶爆容量 1 的广播通道，确保 rx 收到 RecvError::Lagged。
        assert!(registry.finish(&target_id, SideChannelStatus::Done, Some("ok".into())));
        let (other_id, _other_cancel) = registry.start("other".into(), "noise".into());
        let _ = registry.cancel(&other_id);

        let cancel = CancellationToken::new();
        let res = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            wait_side_channel_terminal(&registry, &target_id, &mut rx, &cancel),
        )
        .await
        .expect("Lagged 后必须通过权威查询立即结算，不得挂死");
        assert_eq!(res, Ok(()));
        assert!(matches!(
            side_channel_terminal_from_info(None),
            Some(Err(_))
        ));
    }

    #[tokio::test]
    async fn side_channel_wait_continues_while_running_after_lag() {
        let registry = SideChannelRegistry::with_capacity(1);
        let (target_id, _cancel) = registry.start("explorer".into(), "task".into());
        let mut rx = registry.subscribe_events();
        let (noise_id, _noise_cancel) = registry.start("noise".into(), "1".into());
        let _ = registry.cancel(&noise_id);

        let reg_clone = registry.clone();
        let id_clone = target_id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            reg_clone.finish(&id_clone, SideChannelStatus::Error, Some("boom".into()));
        });

        let cancel = CancellationToken::new();
        let res = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            wait_side_channel_terminal(&registry, &target_id, &mut rx, &cancel),
        )
        .await
        .expect("目标仍运行时遇到 Lagged 应继续等待终态");
        assert_eq!(res, Err("boom".into()));
    }
}
