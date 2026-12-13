//! Tokio 异步宿主机运行时与 GPUI 主线程 120Hz 事件合批桥接。
//!
//! 职责：
//! 1. 修复 Finder/Dock 启动时的 PATH 并恢复上次工作区；
//! 2. 创建共享 `tokio::runtime::Runtime` 并注入 [`MinimalAgent`]；
//! 3. 通过 [`GpuiPlatformSink`] 接管 `HostPlatformSink`；
//! 4. 将 `subscribe_session()` 与 `subscribe_background()` 的 broadcast 事件流
//!    直接送入 GPUI 前台协程（对流式 delta 应用 8ms/120Hz 合批，对状态控制事件 0ms 直通）；
//! 5. 以单槽覆盖方式保存最新 CDP Screencast 帧，杜绝解码积压。

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_kit::{App, Global};
use parking_lot::Mutex;
use zhuye_desktop_host::services::browser::{BrowserFramePayload, BrowserWorkbenchSnapshot};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_desktop_host::{BoxFuture, HostPlatformSink};
use zhuye_protocol::{Event, EventMsg, ThreadId};

use crate::stores::agent_store::AgentStoreHandle;
use crate::stores::browser_store::BrowserStoreHandle;

const DELTA_COALESCE_WINDOW: Duration = Duration::from_millis(8);
const BG_COALESCE_WINDOW: Duration = Duration::from_millis(16);
const MAX_BATCH_SIZE: usize = 256;

/// 前台广播转发消息。
#[derive(Debug, Clone)]
pub enum ForegroundSignal {
    Event(Box<Event>),
    LagGap(u64),
}

/// 后台会话广播转发消息。
#[derive(Debug, Clone)]
pub enum BackgroundSignal {
    Event {
        session_id: String,
        event: Box<Event>,
    },
    LagGap(u64),
}

/// 浏览器引擎实时推送消息（零 Base64 帧流 + 多标签/接管快照）。
#[derive(Debug, Clone)]
pub enum BrowserSignal {
    FrameWake,
    State(Box<BrowserWorkbenchSnapshot>),
}

/// GPUI 宿主事件接收器实现（替代过渡期 `TauriHostSink`）。
pub struct GpuiPlatformSink {
    tokio_handle: tokio::runtime::Handle,
    fg_tx: UnboundedSender<ForegroundSignal>,
    br_tx: UnboundedSender<BrowserSignal>,
    latest_browser_frames: Arc<Mutex<HashMap<String, BrowserFramePayload>>>,
    browser_frames_pending: Arc<AtomicBool>,
    latest_browser_jpeg: Arc<Mutex<Option<String>>>,
    browser_frame_seq: Arc<AtomicU64>,
}

impl GpuiPlatformSink {
    fn new(
        tokio_handle: tokio::runtime::Handle,
        fg_tx: UnboundedSender<ForegroundSignal>,
        br_tx: UnboundedSender<BrowserSignal>,
        latest_browser_frames: Arc<Mutex<HashMap<String, BrowserFramePayload>>>,
        browser_frames_pending: Arc<AtomicBool>,
        latest_browser_jpeg: Arc<Mutex<Option<String>>>,
        browser_frame_seq: Arc<AtomicU64>,
    ) -> Self {
        Self {
            tokio_handle,
            fg_tx,
            br_tx,
            latest_browser_frames,
            browser_frames_pending,
            latest_browser_jpeg,
            browser_frame_seq,
        }
    }
}

impl HostPlatformSink for GpuiPlatformSink {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn emit_agent_event(&self, event: Event) {
        let _ = self
            .fg_tx
            .unbounded_send(ForegroundSignal::Event(Box::new(event)));
    }

    fn emit_browser_frame(&self, base64_jpeg: &str) {
        *self.latest_browser_jpeg.lock() = Some(base64_jpeg.to_string());
        self.browser_frame_seq.fetch_add(1, Ordering::Release);
    }

    fn prefers_binary_browser_frames(&self) -> bool {
        true
    }

    fn emit_browser_frame_v2(&self, frame: BrowserFramePayload) {
        // 单槽按 tab 覆盖：未消费旧帧立即随 OwnedMachPort / Arc<Vec<u8>> Drop 释放，绝不在通道堆积陈旧帧。
        let tab_id = frame.tab_id().0.clone();
        self.latest_browser_frames.lock().insert(tab_id, frame);
        if self
            .browser_frames_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            let _ = self.br_tx.unbounded_send(BrowserSignal::FrameWake);
        }
    }

    fn emit_browser_state(&self, snapshot: BrowserWorkbenchSnapshot) {
        let _ = self
            .br_tx
            .unbounded_send(BrowserSignal::State(Box::new(snapshot)));
    }

    fn spawn_task(&self, fut: BoxFuture) {
        self.tokio_handle.spawn(fut);
    }
}

/// 全局宿主机运行时句柄（供所有纯 Rust GPUI 视图与控制器直接调用后端服务）。
///
/// 内部 `tokio` 运行时与浏览器单槽帧缓冲均保持私有，外部只通过 [`Self::spawn`]、
/// [`Self::tokio_handle`] 与 [`Self::browser_frame_if_newer`] 等领域安全入口访问。
#[derive(Clone)]
pub struct HostRuntime {
    tokio: Arc<tokio::runtime::Runtime>,
    pub agent: MinimalAgent,
    latest_browser_jpeg: Arc<Mutex<Option<String>>>,
    browser_frame_seq: Arc<AtomicU64>,
}

impl Global for HostRuntime {}

impl HostRuntime {
    /// 在宿主共享 Tokio 运行时上派生异步任务。
    pub fn spawn<F>(&self, fut: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.tokio.spawn(fut)
    }

    /// 注入克隆后的 `MinimalAgent` 在宿主 Tokio 运行时上派生任务（避免闭包内借用冲突与散落 `.agent.clone()`）。
    pub fn spawn_agent<F, Fut, T>(&self, f: F) -> tokio::task::JoinHandle<T>
    where
        F: FnOnce(MinimalAgent) -> Fut,
        Fut: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.tokio.spawn(f(self.agent.clone()))
    }

    /// 返回共享 Tokio 运行时的轻量句柄（供需要 `.handle()` 的长寿命驱动绑定）。
    pub fn tokio_handle(&self) -> tokio::runtime::Handle {
        self.tokio.handle().clone()
    }

    /// 若有更新序列号的受控浏览器截图帧，返回 `(seq, data_url)`。
    pub fn browser_frame_if_newer(&self, rendered_seq: u64) -> Option<(u64, String)> {
        let seq = self.browser_frame_seq.load(Ordering::Acquire);
        if seq <= rendered_seq {
            return None;
        }
        let jpg = self.latest_browser_jpeg.lock().clone()?;
        Some((seq, jpg))
    }

    /// 测试专用：在宿主机单线程 Tokio 运行时上同步驱动异步 future。
    #[cfg(any(test, feature = "test-support"))]
    pub fn block_on<F: std::future::Future>(&self, fut: F) -> F::Output {
        self.tokio.block_on(fut)
    }

    /// 启动纯 Rust 宿主机运行时与前/后台事件转发泵。
    pub fn boot(cx: &mut App) -> anyhow::Result<Self> {
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .thread_name("zhuye-host-worker")
                .enable_all()
                .build()?,
        );

        // 先于任何工具、MCP、LSP 派生执行 GUI PATH 修复。
        zhuye_desktop_host::fix_process_path();

        let (fg_tx, fg_rx) = unbounded::<ForegroundSignal>();
        let (bg_tx, bg_rx) = unbounded::<BackgroundSignal>();
        let (br_tx, br_rx) = unbounded::<BrowserSignal>();
        let latest_browser_frames = Arc::new(Mutex::new(HashMap::new()));
        let browser_frames_pending = Arc::new(AtomicBool::new(false));
        let latest_browser_jpeg = Arc::new(Mutex::new(None));
        let browser_frame_seq = Arc::new(AtomicU64::new(0));

        let agent = MinimalAgent::new_empty();
        agent.restore_last_used_workspace();
        agent.set_tokio_handle(tokio_rt.handle().clone());
        agent.set_platform_sink(Arc::new(GpuiPlatformSink::new(
            tokio_rt.handle().clone(),
            fg_tx.clone(),
            br_tx,
            Arc::clone(&latest_browser_frames),
            Arc::clone(&browser_frames_pending),
            Arc::clone(&latest_browser_jpeg),
            Arc::clone(&browser_frame_seq),
        )));

        let session_rx = agent.subscribe_session();
        let background_rx = agent.subscribe_background();
        let agent_for_install = agent.clone();
        agent_for_install.mark_install_started();

        tokio_rt.spawn(async move {
            agent_for_install.install_agent_thread().await;
        });

        spawn_session_pump(&tokio_rt, session_rx, fg_tx);
        spawn_background_pump(&tokio_rt, background_rx, bg_tx);
        spawn_gpui_foreground_consumer(fg_rx, agent.clone(), cx);
        spawn_gpui_background_consumer(bg_rx, agent.clone(), cx);
        spawn_gpui_browser_consumer(br_rx, latest_browser_frames, browser_frames_pending, cx);

        let runtime = Self {
            tokio: tokio_rt,
            agent,
            latest_browser_jpeg,
            browser_frame_seq,
        };
        cx.set_global(runtime.clone());
        Ok(runtime)
    }

    /// 无头测试专用的运行时启动入口（不派生会跨线程唤醒 `TestScheduler` 的后台 OS 泵线程）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn boot_for_test(agent: MinimalAgent, cx: &mut App) -> anyhow::Result<Self> {
        let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?,
        );
        let (fg_tx, _fg_rx) = unbounded::<ForegroundSignal>();
        let (br_tx, _br_rx) = unbounded::<BrowserSignal>();
        let latest_browser_frames = Arc::new(Mutex::new(HashMap::new()));
        let browser_frames_pending = Arc::new(AtomicBool::new(false));
        let latest_browser_jpeg = Arc::new(Mutex::new(None));
        let browser_frame_seq = Arc::new(AtomicU64::new(0));

        agent.set_tokio_handle(tokio_rt.handle().clone());
        agent.set_platform_sink(Arc::new(GpuiPlatformSink::new(
            tokio_rt.handle().clone(),
            fg_tx,
            br_tx,
            latest_browser_frames,
            browser_frames_pending,
            Arc::clone(&latest_browser_jpeg),
            Arc::clone(&browser_frame_seq),
        )));

        let runtime = Self {
            tokio: tokio_rt,
            agent,
            latest_browser_jpeg,
            browser_frame_seq,
        };
        cx.set_global(runtime.clone());
        Ok(runtime)
    }
}

fn spawn_session_pump(
    rt: &tokio::runtime::Runtime,
    mut rx: tokio::sync::broadcast::Receiver<Event>,
    tx: UnboundedSender<ForegroundSignal>,
) {
    rt.spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if tx
                        .unbounded_send(ForegroundSignal::Event(Box::new(event)))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                    if tx
                        .unbounded_send(ForegroundSignal::LagGap(dropped))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn spawn_background_pump(
    rt: &tokio::runtime::Runtime,
    mut rx: tokio::sync::broadcast::Receiver<(ThreadId, Event)>,
    tx: UnboundedSender<BackgroundSignal>,
) {
    rt.spawn(async move {
        loop {
            match rx.recv().await {
                Ok((tid, event)) => {
                    let msg = BackgroundSignal::Event {
                        session_id: tid.to_string(),
                        event: Box::new(event),
                    };
                    if tx.unbounded_send(msg).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                    if tx
                        .unbounded_send(BackgroundSignal::LagGap(dropped))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn is_streaming_delta(sig: &ForegroundSignal) -> bool {
    let ForegroundSignal::Event(event) = sig else {
        return false;
    };
    matches!(
        &event.msg,
        EventMsg::AgentMessageDelta(_)
            | EventMsg::ThinkingDelta(_)
            | EventMsg::ToolCallArgsDelta(_)
            | EventMsg::ToolCallOutputDelta(_)
    )
}

fn spawn_gpui_foreground_consumer(
    mut rx: UnboundedReceiver<ForegroundSignal>,
    agent: MinimalAgent,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(first) = rx.next().await {
            // 流式 delta 合批等待 8ms（120Hz 帧窗口）；控制/审批事件 0ms 立即刷出。
            if is_streaming_delta(&first) {
                cx.background_executor().timer(DELTA_COALESCE_WINDOW).await;
            }

            let mut events = Vec::with_capacity(16);
            let mut had_gap = false;
            match first {
                ForegroundSignal::Event(e) => events.push(*e),
                ForegroundSignal::LagGap(_) => had_gap = true,
            }
            while events.len() < MAX_BATCH_SIZE
                && let Ok(next) = rx.try_recv()
            {
                match next {
                    ForegroundSignal::Event(e) => events.push(*e),
                    ForegroundSignal::LagGap(_) => had_gap = true,
                }
            }

            cx.update(|cx| {
                if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
                    handle.0.update(cx, |store, cx| {
                        store.ingest_foreground_batch(&events, had_gap, &agent, cx);
                    });
                }
            });
        }
    })
    .detach();
}

fn spawn_gpui_background_consumer(
    mut rx: UnboundedReceiver<BackgroundSignal>,
    agent: MinimalAgent,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        while let Some(first) = rx.next().await {
            // 后台会话高频流式事件以 16ms 合批消化，控制/终止事件仍立即刷出。
            let is_delta = matches!(
                &first,
                BackgroundSignal::Event { event, .. }
                    if matches!(
                        &event.msg,
                        EventMsg::AgentMessageDelta(_)
                            | EventMsg::ThinkingDelta(_)
                            | EventMsg::ToolCallArgsDelta(_)
                            | EventMsg::ToolCallOutputDelta(_)
                    )
            );
            if is_delta {
                cx.background_executor().timer(BG_COALESCE_WINDOW).await;
            }
            let mut batch = vec![first];
            while batch.len() < MAX_BATCH_SIZE
                && let Ok(next) = rx.try_recv()
            {
                batch.push(next);
            }

            let updated = || {
                cx.update(|cx| {
                    if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
                        handle.0.update(cx, |store, cx| {
                            let mut had_gap = false;
                            for item in batch {
                                match item {
                                    BackgroundSignal::Event { session_id, event } => {
                                        store.ingest_background_event(&session_id, &event, cx);
                                    }
                                    BackgroundSignal::LagGap(_) => had_gap = true,
                                }
                            }
                            if had_gap {
                                store.reconcile_background_with_host(&agent, cx);
                            }
                        });
                    }
                });
            };
            updated();
        }
    })
    .detach();
}

fn spawn_gpui_browser_consumer(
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

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
