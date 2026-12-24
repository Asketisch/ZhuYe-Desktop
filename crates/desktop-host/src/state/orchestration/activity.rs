//! Activity logger 订阅 task。
//!
//! `install_agent_thread` 调 [`subscribe_activity_logger`],spawn 一个独立
//! task 拿 `subscribe_session()` 的 receiver,把每个 `Event` 经
//! `zhuye_telemetry::activity::map_event`(上游收编版,剥 tauri)映射成
//! `ActivityEvent` 写入 `ActivityLogger`。
//!
//! 与 [`crate::events::forward_agent_events`] 并行 —— 后者把 Event 推给
//! Tauri webview(`zhuye_event` channel),本 task 把 Event 沉淀成本地审计
//! timeline。两者互不阻塞(各自独立的 broadcast receiver)。
//!
//! logger 经 `ActivityLog` 句柄逐事件取用:Inbox「清空」原地换新 logger
//! 后,本 task 自动写进新实例,不需要重启订阅。
//!
//! 写盘经有界 `mpsc` 交给独立 `spawn_blocking` 单写者串行落盘，避免 `flock + flush`
//! 阻塞 tokio worker；广播落后或写队列背压时在时间线中显式写入缺口记录。

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{broadcast, mpsc};
use zhuye_protocol::{Actor, Event};

use crate::domain::activity::{ActivityEvent, ActivityKind, ActivityLevel, map_event};
use crate::state::MinimalAgent;

const ACTIVITY_WRITER_CAP: usize = 512;

/// 按已解析配置构造共享 Activity 日志；关闭 telemetry 时退化为纯内存。
pub fn build_activity_log_for_config(
    cfg: &zhuye_config::ZhuyeConfig,
) -> std::sync::Arc<crate::domain::activity::ActivityLog> {
    let enabled = cfg
        .telemetry
        .as_ref()
        .is_none_or(|section| section.activity_enabled());
    if enabled {
        crate::domain::activity::ActivityLog::with_default_home()
    } else {
        crate::domain::activity::ActivityLog::in_memory()
    }
}

/// 构造广播落后或写盘队列背压时的显式缺口记录。
fn activity_gap_event(dropped: u64, source: &str) -> ActivityEvent {
    ActivityEvent::new(
        ActivityKind::Other,
        Actor::system(),
        format!("{source}，已跳过 {dropped} 条记录"),
        ActivityLevel::Warn,
    )
}

/// 尝试将累计缺口标记非阻塞推入写盘队列；写端关闭时返回 `false`。
fn try_flush_gaps(
    writer_tx: &mpsc::Sender<ActivityEvent>,
    lag_dropped: &mut u64,
    queue_dropped: &mut u64,
) -> bool {
    if *lag_dropped > 0 {
        match writer_tx.try_send(activity_gap_event(*lag_dropped, "活动事件广播落后")) {
            Ok(()) => *lag_dropped = 0,
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Closed(_)) => return false,
        }
    }
    if *queue_dropped > 0 {
        match writer_tx.try_send(activity_gap_event(*queue_dropped, "活动日志写盘队列已满"))
        {
            Ok(()) => *queue_dropped = 0,
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Closed(_)) => return false,
        }
    }
    true
}

/// 消费广播事件并映射后送入有界写盘队列；遇 `Lagged` 或背压时显式留痕。
async fn run_activity_loop(
    mut rx: broadcast::Receiver<Event>,
    writer_tx: mpsc::Sender<ActivityEvent>,
) {
    let mut lag_dropped = 0u64;
    let mut queue_dropped = 0u64;
    loop {
        match rx.recv().await {
            Ok(event) => {
                if !try_flush_gaps(&writer_tx, &mut lag_dropped, &mut queue_dropped) {
                    break;
                }
                if let Some(activity) = map_event(&event) {
                    match writer_tx.try_send(activity) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            queue_dropped = queue_dropped.saturating_add(1);
                            tracing::warn!(
                                queue_dropped,
                                "[activity] writer queue full; pending gap marker"
                            );
                        }
                        Err(TrySendError::Closed(_)) => break,
                    }
                }
            }
            Err(RecvError::Lagged(n)) => {
                lag_dropped = lag_dropped.saturating_add(n);
                tracing::warn!("[activity] lagged by {n} events, recording gap marker");
                if !try_flush_gaps(&writer_tx, &mut lag_dropped, &mut queue_dropped) {
                    break;
                }
            }
            Err(RecvError::Closed) => {
                if lag_dropped > 0 {
                    let _ = writer_tx
                        .send(activity_gap_event(lag_dropped, "活动事件广播落后"))
                        .await;
                }
                if queue_dropped > 0 {
                    let _ = writer_tx
                        .send(activity_gap_event(queue_dropped, "活动日志写盘队列已满"))
                        .await;
                }
                tracing::info!("[activity] broadcast closed, subscription exiting");
                break;
            }
        }
    }
}

/// spawn activity logger 订阅 task(幂等:可多次调,每次多一个 receiver)。
pub fn subscribe_activity_logger(agent: &MinimalAgent) {
    let log = agent.activity_log();
    let rx = agent.subscribe_session();
    let (writer_tx, mut writer_rx) = mpsc::channel::<ActivityEvent>(ACTIVITY_WRITER_CAP);
    tokio::task::spawn_blocking(move || {
        while let Some(activity) = writer_rx.blocking_recv() {
            if let Err(e) = log.record(activity) {
                tracing::warn!("[activity] record failed: {e}");
            }
        }
    });
    agent.spawn_task(async move {
        tracing::info!("[zhuye-gui] activity logger subscription started");
        run_activity_loop(rx, writer_tx).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::activity::{ActivityFilter, ActivityLog};
    use zhuye_protocol::{EventMsg, PermissionMode, PermissionModeChangedEvent};

    #[tokio::test]
    async fn lag_records_visible_gap_event_and_keeps_consuming() {
        let log = ActivityLog::in_memory();
        let (tx, rx) = broadcast::channel::<Event>(2);
        let (writer_tx, mut writer_rx) = mpsc::channel::<ActivityEvent>(16);
        let log_writer = log.clone();
        let writer = tokio::task::spawn_blocking(move || {
            while let Some(activity) = writer_rx.blocking_recv() {
                log_writer.record(activity).unwrap();
            }
        });
        // 先连续发送超过容量 2 的可映射事件再启动消费者，确定性触发 RecvError::Lagged。
        for _ in 0..5 {
            let _ = tx.send(Event::new(
                "m",
                EventMsg::PermissionModeChanged(PermissionModeChangedEvent {
                    from: PermissionMode::Auto,
                    to: PermissionMode::Prompt,
                }),
            ));
        }
        drop(tx);
        let consumer = tokio::spawn(run_activity_loop(rx, writer_tx));
        consumer.await.unwrap();
        writer.await.unwrap();

        let entries = log.get().list(&ActivityFilter::default());
        assert!(
            entries.iter().any(|e| {
                e.kind == ActivityKind::Other
                    && e.level == ActivityLevel::Warn
                    && e.summary.contains("已跳过")
            }),
            "落后期间应在 ActivityLog 写入缺口记录，实际: {entries:?}"
        );
        assert!(
            entries
                .iter()
                .any(|e| e.kind == ActivityKind::PermissionModeChanged),
            "缺口之后仍应继续记录正常事件，实际: {entries:?}"
        );
    }
}
