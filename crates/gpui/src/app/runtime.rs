//! Tokio 异步宿主机运行时与 GPUI 主线程 120Hz 事件合批桥接。
//!
//! 职责：
//! 1. 修复 Finder/Dock 启动时的 PATH 并恢复上次工作区；
//! 2. 创建共享 `tokio::runtime::Runtime` 并注入 [`MinimalAgent`]；
//! 3. 通过 [`GpuiPlatformSink`] 接管 `HostPlatformSink`；
//! 4. 将 `subscribe_scoped_events()` 的单一 FIFO 作用域事件流送入 GPUI 主协程，
//!    保证跨会话降级与新建目录切换时的严格因果序与窗口边界；
//! 5. 提供 `spawn_transition` FIFO 串行调度，防止快速连续切换工作区/会话在异步池乱序互踩；
//! 6. 以单槽覆盖方式保存最新 CDP Screencast 帧，杜绝解码积压。

#[path = "event_pump.rs"]
mod event_pump;

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::{App, Global};
use parking_lot::Mutex;
use zhuye_desktop_host::services::browser::{BrowserFramePayload, BrowserWorkbenchSnapshot};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_desktop_host::{BoxFuture, HostPlatformSink, ScopedSessionEvent};
use zhuye_protocol::Event;

pub use event_pump::{BrowserSignal, ScopedSignal};
use event_pump::{
    spawn_gpui_browser_consumer, spawn_gpui_scoped_consumer, spawn_scoped_event_pump,
};

type TransitionTail = Mutex<Option<tokio::sync::oneshot::Receiver<()>>>;

/// GPUI 宿主事件接收器实现（替代过渡期 `TauriHostSink`）。
pub struct GpuiPlatformSink {
    tokio_handle: tokio::runtime::Handle,
    scoped_tx: UnboundedSender<ScopedSignal>,
    br_tx: UnboundedSender<BrowserSignal>,
    latest_browser_frames: Arc<Mutex<HashMap<String, BrowserFramePayload>>>,
    browser_frames_pending: Arc<AtomicBool>,
    latest_browser_jpeg: Arc<Mutex<Option<String>>>,
    browser_frame_seq: Arc<AtomicU64>,
}

impl GpuiPlatformSink {
    fn new(
        tokio_handle: tokio::runtime::Handle,
        scoped_tx: UnboundedSender<ScopedSignal>,
        br_tx: UnboundedSender<BrowserSignal>,
        latest_browser_frames: Arc<Mutex<HashMap<String, BrowserFramePayload>>>,
        browser_frames_pending: Arc<AtomicBool>,
        latest_browser_jpeg: Arc<Mutex<Option<String>>>,
        browser_frame_seq: Arc<AtomicU64>,
    ) -> Self {
        Self {
            tokio_handle,
            scoped_tx,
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
            .scoped_tx
            .unbounded_send(ScopedSignal::Event(Box::new(ScopedSessionEvent {
                session_id: None,
                event,
            })));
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

    fn emit_desktop_plugin_event(&self, event: zhuye_plugin_api::DesktopUiEvent) {
        let _ = self
            .scoped_tx
            .unbounded_send(ScopedSignal::DesktopPlugin(Box::new(event)));
    }

    fn spawn_task(&self, fut: BoxFuture) {
        self.tokio_handle.spawn(fut);
    }
}

/// 全局宿主机运行时句柄（供所有纯 Rust GPUI 视图与控制器直接调用后端服务）。
///
/// 内部 `tokio` 运行时与浏览器单槽帧缓冲均保持私有，外部只通过 [`Self::spawn`]、
/// [`Self::spawn_transition`]、[`Self::tokio_handle`] 与 [`Self::browser_frame_if_newer`] 等领域安全入口访问。
#[derive(Clone)]
pub struct HostRuntime {
    tokio: Arc<tokio::runtime::Runtime>,
    pub agent: MinimalAgent,
    transition_tail: Arc<TransitionTail>,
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

    /// 按 GPUI 发起的精确 FIFO 顺序串行执行会话/工作区切换任务，杜绝并发切换在异步线程池乱序互踩。
    pub fn spawn_transition<F>(&self, fut: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let (next_tx, next_rx) = tokio::sync::oneshot::channel();
        let prev_rx = (*self.transition_tail.lock()).replace(next_rx);
        self.tokio.spawn(async move {
            if let Some(rx) = prev_rx {
                let _ = rx.await;
            }
            struct ReleaseOnDrop(Option<tokio::sync::oneshot::Sender<()>>);
            impl Drop for ReleaseOnDrop {
                fn drop(&mut self) {
                    if let Some(tx) = self.0.take() {
                        let _ = tx.send(());
                    }
                }
            }
            let _release = ReleaseOnDrop(Some(next_tx));
            fut.await
        })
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

    /// 启动纯 Rust 宿主机运行时与统一作用域事件转发泵。
    pub fn boot(cx: &mut App) -> anyhow::Result<Self> {
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .thread_name("zhuye-host-worker")
                .enable_all()
                .build()?,
        );

        // 先于任何工具、MCP、LSP 派生执行 GUI PATH 修复。
        zhuye_desktop_host::fix_process_path();

        let (scoped_tx, scoped_rx) = unbounded::<ScopedSignal>();
        let (br_tx, br_rx) = unbounded::<BrowserSignal>();
        let latest_browser_frames = Arc::new(Mutex::new(HashMap::new()));
        let browser_frames_pending = Arc::new(AtomicBool::new(false));
        let latest_browser_jpeg = Arc::new(Mutex::new(None));
        let browser_frame_seq = Arc::new(AtomicU64::new(0));

        let agent = MinimalAgent::try_new_empty().map_err(anyhow::Error::msg)?;
        agent.restore_last_used_workspace();
        agent.set_tokio_handle(tokio_rt.handle().clone());
        agent.set_platform_sink(Arc::new(GpuiPlatformSink::new(
            tokio_rt.handle().clone(),
            scoped_tx.clone(),
            br_tx,
            Arc::clone(&latest_browser_frames),
            Arc::clone(&browser_frames_pending),
            Arc::clone(&latest_browser_jpeg),
            Arc::clone(&browser_frame_seq),
        )));

        let scoped_broadcast_rx = agent.subscribe_scoped_events();
        let agent_for_install = agent.clone();
        agent_for_install.mark_install_started();

        let scoped_tx_install = scoped_tx.clone();
        tokio_rt.spawn(async move {
            agent_for_install.install_agent_thread().await;
            zhuye_desktop_host::services::connect::sync_remote_extension_runtime(
                &agent_for_install,
            )
            .await;
            let _ = scoped_tx_install.unbounded_send(ScopedSignal::SyncPlugins);
        });

        spawn_scoped_event_pump(&tokio_rt, scoped_broadcast_rx, scoped_tx);
        spawn_gpui_scoped_consumer(scoped_rx, agent.clone(), cx);
        spawn_gpui_browser_consumer(br_rx, latest_browser_frames, browser_frames_pending, cx);

        let runtime = Self {
            tokio: tokio_rt,
            agent,
            transition_tail: Arc::new(Mutex::new(None)),
            latest_browser_jpeg,
            browser_frame_seq,
        };
        cx.set_global(runtime.clone());
        crate::stores::plugin_ui::PluginUiStore::init(cx);
        Ok(runtime)
    }

    /// 无头测试专用的运行时启动入口（不派生会跨线程唤醒 `TestScheduler` 的后台 OS 泵线程）。
    ///
    /// 事件接收端直接丢弃：常规单测继续手工构造事件并走 `ingest_foreground_batch`。
    #[cfg(any(test, feature = "test-support"))]
    pub fn boot_for_test(agent: MinimalAgent, cx: &mut App) -> anyhow::Result<Self> {
        Self::boot_for_test_inner(agent, cx, false)
    }

    /// 全栈测试专用入口：保留事件接收端，在测试线程持有的单线程 Tokio 运行时上
    /// 启动生产同款 `subscribe_scoped_events` / `spawn_scoped_event_pump` /
    /// `spawn_gpui_scoped_consumer`。不走多线程 `boot`，避免跨线程唤醒测试调度器。
    ///
    /// 由调用方安装线程。阻塞线程的插件回推经当前线程 Tokio 转交。
    #[cfg(any(test, feature = "test-support"))]
    pub fn boot_for_test_with_pump(agent: MinimalAgent, cx: &mut App) -> anyhow::Result<Self> {
        Self::boot_for_test_inner(agent, cx, true)
    }

    /// 测试启动公共装配：单线程 Tokio + 平台 sink；`with_pump` 决定是否接上生产事件泵。
    #[cfg(any(test, feature = "test-support"))]
    fn boot_for_test_inner(
        agent: MinimalAgent,
        cx: &mut App,
        with_pump: bool,
    ) -> anyhow::Result<Self> {
        let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?,
        );
        let (scoped_tx, scoped_rx) = unbounded::<ScopedSignal>();
        let (br_tx, br_rx) = unbounded::<BrowserSignal>();
        let latest_browser_frames = Arc::new(Mutex::new(HashMap::new()));
        let browser_frames_pending = Arc::new(AtomicBool::new(false));
        let latest_browser_jpeg = Arc::new(Mutex::new(None));
        let browser_frame_seq = Arc::new(AtomicU64::new(0));

        // 桌面插件扫描会在阻塞线程上回推注册表。只让当前线程运行时唤醒
        // GPUI 的本地测试调度器，保留生产作用域事件泵和消费者的原始路径。
        let sink_tx = if with_pump {
            use futures::StreamExt as _;
            let (tx, mut rx) = unbounded();
            let ui_tx = scoped_tx.clone();
            tokio_rt.spawn(async move {
                while let Some(signal) = rx.next().await {
                    if ui_tx.unbounded_send(signal).is_err() {
                        break;
                    }
                }
            });
            tx
        } else {
            scoped_tx.clone()
        };
        agent.set_tokio_handle(tokio_rt.handle().clone());
        agent.set_platform_sink(Arc::new(GpuiPlatformSink::new(
            tokio_rt.handle().clone(),
            sink_tx,
            br_tx,
            Arc::clone(&latest_browser_frames),
            Arc::clone(&browser_frames_pending),
            Arc::clone(&latest_browser_jpeg),
            Arc::clone(&browser_frame_seq),
        )));

        if with_pump {
            // 先订阅再派生泵，保证后续宿主事件不会在订阅空窗丢失。
            let scoped_broadcast_rx = agent.subscribe_scoped_events();
            spawn_scoped_event_pump(&tokio_rt, scoped_broadcast_rx, scoped_tx);
            spawn_gpui_scoped_consumer(scoped_rx, agent.clone(), cx);
            spawn_gpui_browser_consumer(br_rx, latest_browser_frames, browser_frames_pending, cx);
        } else {
            // 常规单测丢弃接收端，保持与历史夹具完全一致的静默通道。
            drop(scoped_rx);
            drop(br_rx);
        }

        let runtime = Self {
            tokio: tokio_rt,
            agent,
            transition_tail: Arc::new(Mutex::new(None)),
            latest_browser_jpeg,
            browser_frame_seq,
        };
        cx.set_global(runtime.clone());
        crate::stores::plugin_ui::PluginUiStore::init(cx);
        Ok(runtime)
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
