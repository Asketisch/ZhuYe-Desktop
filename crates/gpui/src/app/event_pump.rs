//! 宿主机统一作用域事件泵与浏览器事件消费协程（维持严格因果序与单槽图像防积压）。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui_kit::App;
use parking_lot::Mutex;
use zhuye_desktop_host::ScopedSessionEvent;
use zhuye_desktop_host::services::browser::{BrowserFramePayload, BrowserWorkbenchSnapshot};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::EventMsg;

use crate::stores::agent_store::AgentStoreHandle;
use crate::stores::browser_store::BrowserStoreHandle;

const DELTA_COALESCE_WINDOW: Duration = Duration::from_millis(8);
const MAX_BATCH_SIZE: usize = 256;

/// 统一作用域事件通道转发消息（收敛原前/后台双通道，保障跨会话降级因果序）。
#[derive(Debug, Clone)]
pub enum ScopedSignal {
    Event(Box<ScopedSessionEvent>),
    LagGap(u64),
    SyncPlugins,
}

/// 浏览器引擎实时推送消息（零 Base64 帧流 + 多标签/接管快照）。
#[derive(Debug, Clone)]
pub enum BrowserSignal {
    FrameWake,
    State(Box<BrowserWorkbenchSnapshot>),
}

/// 从统一 FIFO 作用域 broadcast 抽取事件，投递至 GPUI 消费者。
pub(super) fn spawn_scoped_event_pump(
    rt: &tokio::runtime::Runtime,
    mut rx: tokio::sync::broadcast::Receiver<ScopedSessionEvent>,
    tx: UnboundedSender<ScopedSignal>,
) {
    rt.spawn(async move {
        loop {
            match rx.recv().await {
                Ok(scoped) => {
                    if tx
                        .unbounded_send(ScopedSignal::Event(Box::new(scoped)))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                    if tx.unbounded_send(ScopedSignal::LagGap(dropped)).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn is_streaming_delta(sig: &ScopedSignal) -> bool {
    let ScopedSignal::Event(scoped) = sig else {
        return false;
    };
    matches!(
        &scoped.event.msg,
        EventMsg::AgentMessageDelta(_)
            | EventMsg::ThinkingDelta(_)
            | EventMsg::ToolCallArgsDelta(_)
            | EventMsg::ToolCallOutputDelta(_)
    )
}

/// 在 GPUI 主线程顺序合批消化统一作用域事件（流式 delta 8ms 合批，控制/终止事件 0ms 直通）。
pub(super) fn spawn_gpui_scoped_consumer(
    mut rx: UnboundedReceiver<ScopedSignal>,
    agent: MinimalAgent,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(first) = rx.next().await {
            if is_streaming_delta(&first) {
                cx.background_executor().timer(DELTA_COALESCE_WINDOW).await;
            }

            let mut events = Vec::with_capacity(16);
            let mut had_gap = false;
            let mut sync_plugins = false;
            match first {
                ScopedSignal::Event(scoped) => events.push(*scoped),
                ScopedSignal::LagGap(_) => had_gap = true,
                ScopedSignal::SyncPlugins => sync_plugins = true,
            }
            while events.len() < MAX_BATCH_SIZE
                && let Ok(next) = rx.try_recv()
            {
                match next {
                    ScopedSignal::Event(scoped) => events.push(*scoped),
                    ScopedSignal::LagGap(_) => had_gap = true,
                    ScopedSignal::SyncPlugins => sync_plugins = true,
                }
            }
            if !sync_plugins {
                sync_plugins = events.iter().any(|s| {
                    matches!(
                        &s.event.msg,
                        EventMsg::PluginLoaded(_)
                            | EventMsg::PluginsConfigured(_)
                            | EventMsg::PluginState(_)
                            | EventMsg::ConfigReloaded(_)
                            | EventMsg::ExtensionsRescanned(_)
                    )
                });
            }

            cx.update(|cx| {
                if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
                    handle.0.update(cx, |store, cx| {
                        store.ingest_scoped_batch(&events, had_gap, &agent, cx);
                    });
                }
                if sync_plugins {
                    crate::ui::nav::ShellActions::sync_active_plugins(cx);
                }
            });
        }
    })
    .detach();
}

/// 在 GPUI 主线程合并浏览器快照与最新 Tab 单槽帧缓冲。
pub(super) fn spawn_gpui_browser_consumer(
    mut rx: UnboundedReceiver<BrowserSignal>,
    latest_frames: Arc<Mutex<HashMap<String, BrowserFramePayload>>>,
    frames_pending: Arc<AtomicBool>,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(first) = rx.next().await {
            let mut states = Vec::new();
            let mut wake_frames = false;
            let mut push_sig = |sig: BrowserSignal| match sig {
                BrowserSignal::FrameWake => wake_frames = true,
                BrowserSignal::State(snap) => states.push(*snap),
            };
            push_sig(first);
            while let Ok(next) = rx.try_recv() {
                push_sig(next);
            }
            let drained_frames = if wake_frames || frames_pending.load(Ordering::Acquire) {
                frames_pending.store(false, Ordering::Release);
                std::mem::take(&mut *latest_frames.lock())
            } else {
                HashMap::new()
            };
            cx.update(|cx| {
                if let Some(handle) = cx.try_global::<BrowserStoreHandle>().cloned() {
                    handle.0.update(cx, |store, cx| {
                        for state in states {
                            store.ingest_snapshot(state, cx);
                        }
                        for (_, frame) in drained_frames {
                            store.ingest_frame(frame, cx);
                        }
                    });
                }
            });
        }
    })
    .detach();
}
