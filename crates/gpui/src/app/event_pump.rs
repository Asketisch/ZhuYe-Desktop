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
use crate::stores::plugin_ui::PluginUiStore;

const DELTA_COALESCE_WINDOW: Duration = Duration::from_millis(8);
const MAX_BATCH_SIZE: usize = 256;

/// 统一作用域事件通道转发消息（收敛原前/后台双通道，保障跨会话降级因果序）。
#[derive(Debug, Clone)]
pub enum ScopedSignal {
    Event(Box<ScopedSessionEvent>),
    LagGap(u64),
    SyncPlugins,
    DesktopPlugin(Box<zhuye_plugin_api::DesktopUiEvent>),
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
    let hints_gen = Arc::new(std::sync::atomic::AtomicU64::new(0));
    cx.spawn(async move |cx| {
        while let Some(first) = rx.next().await {
            if is_streaming_delta(&first) {
                cx.background_executor().timer(DELTA_COALESCE_WINDOW).await;
            }

            let mut events = Vec::with_capacity(16);
            let mut desktop_events = Vec::new();
            let mut dropped_total = 0u64;
            let mut sync_plugins = false;
            match first {
                ScopedSignal::Event(scoped) => events.push(*scoped),
                ScopedSignal::LagGap(dropped) => dropped_total = dropped_total.saturating_add(dropped),
                ScopedSignal::SyncPlugins => sync_plugins = true,
                ScopedSignal::DesktopPlugin(ev) => desktop_events.push(*ev),
            }
            while events.len() < MAX_BATCH_SIZE
                && let Ok(next) = rx.try_recv()
            {
                match next {
                    ScopedSignal::Event(scoped) => events.push(*scoped),
                    ScopedSignal::LagGap(dropped) => {
                        dropped_total = dropped_total.saturating_add(dropped);
                    }
                    ScopedSignal::SyncPlugins => sync_plugins = true,
                    ScopedSignal::DesktopPlugin(ev) => desktop_events.push(*ev),
                }
            }
            let had_gap = dropped_total > 0;
            if had_gap {
                tracing::warn!(
                    dropped = dropped_total,
                    "统一作用域事件通道滞后，已丢弃事件并将触发重同步"
                );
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

            let hints_gen_ref = Arc::clone(&hints_gen);
            cx.update(|cx| {
                if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
                    handle.0.update(cx, |store, cx| {
                        store.ingest_scoped_batch(&events, had_gap, &agent, cx);
                    });
                }
                if sync_plugins {
                    crate::ui::nav::ShellActions::sync_active_plugins(cx);
                    if let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned() {
                        // 生产路径：同步磁盘扫描必须移出 UI 主线程。
                        // 测试构建跳过该阻塞刷新：`refresh_desktop_plugins` 会在
                        // `spawn_blocking` 线程经 `emit_desktop_plugin_event` 唤醒
                        // `TestScheduler`。全栈真实回合在会话绑定后可能收到插件
                        // 能力事件，第一批用例要求避开该路径。
                        #[cfg(not(any(test, feature = "test-support")))]
                        {
                            host.spawn_agent(|agent_bg| async move {
                                let _ = tokio::task::spawn_blocking(move || {
                                    zhuye_desktop_host::services::desktop_plugins::refresh_desktop_plugins(
                                        &agent_bg,
                                    );
                                })
                                .await;
                            });
                        }
                        if let Some(store_ent) = PluginUiStore::handle(cx) {
                            let agent_hints = agent.clone();
                            let my_gen = hints_gen_ref.fetch_add(1, Ordering::Relaxed) + 1;
                            let gen_check = Arc::clone(&hints_gen_ref);
                            cx.spawn(async move |cx| {
                                if let Ok(hints) = host
                                    .spawn(async move {
                                        zhuye_desktop_host::services::plugins::list_plugin_ui_hints(
                                            &agent_hints,
                                        )
                                        .await
                                    })
                                    .await
                                    && gen_check.load(Ordering::Relaxed) == my_gen
                                {
                                    cx.update(|cx| {
                                        store_ent.update(cx, |store, cx| {
                                            store.set_ui_hints(hints, cx);
                                        });
                                    });
                                }
                            })
                            .detach();
                        }
                    }
                }
                for dev in desktop_events {
                    dispatch_desktop_plugin_event(dev, cx);
                }
            });
        }
    })
    .detach();
}

fn dispatch_desktop_plugin_event(ev: zhuye_plugin_api::DesktopUiEvent, cx: &mut App) {
    use zhuye_plugin_api::DesktopUiEvent;
    match &ev {
        DesktopUiEvent::RegistryUpdated {
            themes, locales, ..
        } => {
            crate::theme::ThemeState::set_plugin_themes(themes.clone(), cx);
            crate::i18n::overlay::set_plugin_locale_packs(locales.clone());
            cx.refresh_windows();
        }
        DesktopUiEvent::OpenViewRequested { plugin_id, view_id } => {
            crate::ui::nav::NavController::open_plugin_view(plugin_id.clone(), view_id.clone(), cx);
        }
        DesktopUiEvent::ToastRequested { tone, message, .. } => {
            let kind = match tone {
                zhuye_plugin_api::UiTone::Success => crate::stores::aux_types::ToastKind::Success,
                zhuye_plugin_api::UiTone::Warning => crate::stores::aux_types::ToastKind::Warn,
                zhuye_plugin_api::UiTone::Danger => crate::stores::aux_types::ToastKind::Error,
                _ => crate::stores::aux_types::ToastKind::Info,
            };
            if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
                handle.0.update(cx, |store, cx| {
                    store.push_toast(kind, message.clone(), cx);
                });
            }
        }
        DesktopUiEvent::ComposerPrefillRequested { text, .. } => {
            crate::ui::nav::NavController::open_chat_with_prefill(text.clone(), cx);
        }
        _ => {}
    }
    let store_ent = PluginUiStore::init(cx);
    store_ent.update(cx, |store, cx| {
        store.apply_event(ev, cx);
    });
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
