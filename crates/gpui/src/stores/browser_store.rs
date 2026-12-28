//! 受控浏览器前端状态 Store：零轮询事件推送帧缓冲、多标签页状态与 CEF 安装状态。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, Context, Entity, Global, RenderImage};
use image::{Frame, ImageFormat, RgbaImage};
use smallvec::SmallVec;
use zhuye_desktop_host::services::browser::{
    BrowserFramePayload, BrowserStatusDto, BrowserTabId, BrowserTabSnapshot,
    BrowserWorkbenchSnapshot, CefRuntimeStatus, DownloadItem, LeaseStateDto, TabLifecycleState,
};

#[cfg(target_os = "macos")]
use objc2_core_foundation::CFRetained;
#[cfg(target_os = "macos")]
use objc2_core_video::CVPixelBuffer;

/// 前端已解码或零拷贝直通的 GPU 可合成浏览器帧。
#[derive(Clone)]
pub enum BrowserGpuFrame {
    /// 软件光栅化或后台解码后的 BGRA `RenderImage`。
    Image {
        image: Arc<RenderImage>,
        width: u32,
        height: u32,
    },
    /// macOS 跨进程零拷贝 `CVPixelBuffer`（由 `gpui_kit::surface` 直接合成 Metal 纹理）。
    #[cfg(target_os = "macos")]
    MacSurface {
        pixel_buffer: CFRetained<CVPixelBuffer>,
        width: u32,
        height: u32,
    },
}

impl BrowserGpuFrame {
    /// 返回画面像素宽度与高度。
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Image { width, height, .. } => (*width, *height),
            #[cfg(target_os = "macos")]
            Self::MacSurface { width, height, .. } => (*width, *height),
        }
    }
}

/// 全局受控浏览器状态句柄（注入为 `gpui_kit::Global`）。
#[derive(Clone)]
pub struct BrowserStoreHandle(pub Entity<BrowserStore>);

impl Global for BrowserStoreHandle {}

/// 受控浏览器前端响应式 Store。
pub struct BrowserStore {
    workbench: BrowserWorkbenchSnapshot,
    frames: HashMap<BrowserTabId, BrowserGpuFrame>,
    latest_frame: Option<BrowserGpuFrame>,
    latest_tab_id: Option<BrowserTabId>,
    pending_decode: HashMap<BrowserTabId, BrowserFramePayload>,
    decoding_tabs: HashSet<BrowserTabId>,
    frame_seq: u64,
}

impl BrowserStore {
    /// 创建初始空状态浏览器 Store。
    pub fn new() -> Self {
        Self::with_initial_cef(CefRuntimeStatus::default())
    }

    /// 使用预探测到的磁盘 CEF 运行时状态创建浏览器 Store（避免首帧闪烁默认安装提示）。
    pub fn with_initial_cef(cef_runtime: CefRuntimeStatus) -> Self {
        let workbench = BrowserWorkbenchSnapshot {
            cef_runtime,
            ..Default::default()
        };
        Self {
            workbench,
            frames: HashMap::new(),
            latest_frame: None,
            latest_tab_id: None,
            pending_decode: HashMap::new(),
            decoding_tabs: HashSet::new(),
            frame_seq: 0,
        }
    }

    /// 获取最新完整工作台快照。
    pub fn workbench(&self) -> &BrowserWorkbenchSnapshot {
        &self.workbench
    }

    /// 返回当前激活标签页快照（若无则回退首标签）。
    pub fn active_tab(&self) -> Option<&BrowserTabSnapshot> {
        self.workbench
            .active_tab_id
            .as_ref()
            .and_then(|id| self.workbench.tabs.iter().find(|t| &t.tab_id == id))
            .or_else(|| self.workbench.tabs.first())
    }

    /// 导出兼容旧工具栏读数的 [`BrowserStatusDto`]。
    pub fn compat_status(&self) -> BrowserStatusDto {
        let active = self.active_tab();
        BrowserStatusDto {
            running: self.workbench.running,
            url: active.map(|t| t.url.clone()).filter(|u| !u.is_empty()),
            title: active.map(|t| t.title.clone()).filter(|t| !t.is_empty()),
            streaming: active.is_some_and(|t| t.lifecycle == TabLifecycleState::Active),
            message: self.workbench.message.clone(),
        }
    }

    /// 返回当前最可能处于 Agent 驱动中的租约（优先查激活页，否则查任意 `AgentRunning` 页）。
    pub fn active_agent_lease(&self) -> Option<(&BrowserTabSnapshot, &LeaseStateDto)> {
        if let Some(active) = self.active_tab()
            && matches!(active.lease, LeaseStateDto::AgentActive { .. })
        {
            return Some((active, &active.lease));
        }
        self.workbench
            .tabs
            .iter()
            .find(|t| matches!(t.lease, LeaseStateDto::AgentActive { .. }))
            .map(|t| (t, &t.lease))
    }

    /// 返回 CEF 运行时安装与状态信息。
    pub fn cef_runtime(&self) -> &CefRuntimeStatus {
        &self.workbench.cef_runtime
    }

    /// 返回受控下载列表。
    pub fn downloads(&self) -> &[DownloadItem] {
        &self.workbench.downloads
    }

    /// 获取当前激活标签页的可渲染 GPU 帧（不回退其他标签页帧以防切标签串画面）。
    pub fn frame_for_active(&self) -> Option<&BrowserGpuFrame> {
        if let Some(id) = self.workbench.active_tab_id.as_ref() {
            self.frames.get(id)
        } else {
            self.latest_frame.as_ref()
        }
    }

    /// 获取指定标签页的帧，未指定则取当前激活帧。
    pub fn frame_for_tab(&self, tab_id: Option<&BrowserTabId>) -> Option<&BrowserGpuFrame> {
        tab_id
            .and_then(|id| self.frames.get(id))
            .or_else(|| self.frame_for_active())
    }

    /// 已累计收到的画面帧计数。
    pub fn frame_seq(&self) -> u64 {
        self.frame_seq
    }

    /// 接收工作台状态快照更新并通知视图重绘。
    pub fn ingest_snapshot(&mut self, snapshot: BrowserWorkbenchSnapshot, cx: &mut Context<Self>) {
        // 清理已关闭标签页的缓存帧并立即回收不再引用的 GPU 纹理，防止图集 VRAM 泄漏。
        let live: HashSet<&BrowserTabId> = snapshot.tabs.iter().map(|t| &t.tab_id).collect();
        let mut evicted = Vec::new();
        self.frames.retain(|id, frame| {
            if live.contains(id) {
                true
            } else {
                evicted.push(frame.clone());
                false
            }
        });
        let latest_closed = snapshot.tabs.is_empty()
            || self
                .latest_tab_id
                .as_ref()
                .is_some_and(|id| !live.contains(id));
        if latest_closed {
            self.latest_tab_id = None;
            if let Some(prev_latest) = self.latest_frame.take() {
                evicted.push(prev_latest);
            }
        }
        // 先移除 frames 中的引用再逐个释放，确保最后一个 Arc 在 retire_frame_if_unique 内触发 drop_image。
        for old in evicted {
            retire_frame_if_unique(old, cx);
        }
        self.pending_decode.retain(|id, _| live.contains(id));
        self.workbench = snapshot;
        cx.notify();
    }

    /// 接收一帧零 Base64 像素载荷（事件驱动，零 8ms 定时器轮询）。
    pub fn ingest_frame(&mut self, payload: BrowserFramePayload, cx: &mut Context<Self>) {
        match payload {
            #[cfg(target_os = "macos")]
            BrowserFramePayload::MacIoSurface {
                tab_id,
                mach_port,
                width,
                height,
                ..
            } => {
                // 修复原因/依据：忽略已关闭标签页的在途帧，防止向 frames/latest_frame 回填过期图像。
                if !self.workbench.tabs.iter().any(|t| t.tab_id == tab_id) {
                    return;
                }
                if let Some(pb) =
                    crate::widgets::browser::surface_mac::cv_pixel_buffer_from_mach_port(
                        mach_port.raw(),
                    )
                {
                    let gpu = BrowserGpuFrame::MacSurface {
                        pixel_buffer: pb,
                        width,
                        height,
                    };
                    self.frame_seq = self.frame_seq.saturating_add(1);
                    self.latest_tab_id = Some(tab_id.clone());
                    let prev_latest = self.latest_frame.replace(gpu.clone());
                    let prev_tab = self.frames.insert(tab_id, gpu);
                    if let Some(old) = prev_latest {
                        retire_frame_if_unique(old, cx);
                    }
                    if let Some(old) = prev_tab {
                        retire_frame_if_unique(old, cx);
                    }
                    cx.notify();
                } else {
                    tracing::warn!(tab_id = %tab_id, width, height, "IOSurface 转换为 CVPixelBuffer 失败，已丢弃该帧");
                }
                // `mach_port` 在此处离开作用域，RAII 自动调用 `mach_port_deallocate`。
            }
            other => {
                let tid = match &other {
                    BrowserFramePayload::EncodedJpeg { tab_id, .. }
                    | BrowserFramePayload::RawBgra { tab_id, .. } => tab_id.clone(),
                    #[cfg(target_os = "macos")]
                    BrowserFramePayload::MacIoSurface { tab_id, .. } => tab_id.clone(),
                };
                if !self.workbench.tabs.iter().any(|t| t.tab_id == tid) {
                    return;
                }
                self.pending_decode.insert(tid.clone(), other);
                if !self.decoding_tabs.contains(&tid) {
                    self.kick_decode(tid, cx);
                }
            }
        }
    }

    fn kick_decode(&mut self, tab_id: BrowserTabId, cx: &mut Context<Self>) {
        let Some(payload) = self.pending_decode.remove(&tab_id) else {
            self.decoding_tabs.remove(&tab_id);
            return;
        };
        self.decoding_tabs.insert(tab_id.clone());
        cx.spawn(async move |weak, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move { decode_payload_to_render_image(payload) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.decoding_tabs.remove(&tab_id);
                let still_open = this.workbench.tabs.iter().any(|t| t.tab_id == tab_id);
                if let Some((image, width, height)) = decoded {
                    let gpu = BrowserGpuFrame::Image {
                        image,
                        width,
                        height,
                    };
                    // 修复原因/依据：异步解码期间若标签页已关闭，则立即释放图像而不再写回 latest_frame/frames。
                    if still_open {
                        this.frame_seq = this.frame_seq.saturating_add(1);
                        this.latest_tab_id = Some(tab_id.clone());
                        let prev_latest = this.latest_frame.replace(gpu.clone());
                        let prev_tab = this.frames.insert(tab_id.clone(), gpu);
                        if let Some(old) = prev_latest {
                            retire_frame_if_unique(old, cx);
                        }
                        if let Some(old) = prev_tab {
                            retire_frame_if_unique(old, cx);
                        }
                        cx.notify();
                    } else {
                        retire_frame_if_unique(gpu, cx);
                    }
                }
                if still_open && this.pending_decode.contains_key(&tab_id) {
                    this.kick_decode(tab_id, cx);
                } else if !still_open {
                    this.pending_decode.remove(&tab_id);
                }
            });
        })
        .detach();
    }

    /// 测试或离线注入直接已解码图像。
    #[cfg(any(test, feature = "test-support"))]
    pub fn inject_test_frame(
        &mut self,
        tab_id: BrowserTabId,
        image: Arc<RenderImage>,
        width: u32,
        height: u32,
        cx: &mut Context<Self>,
    ) {
        let gpu = BrowserGpuFrame::Image {
            image,
            width,
            height,
        };
        self.latest_tab_id = Some(tab_id.clone());
        let prev_latest = self.latest_frame.replace(gpu.clone());
        let prev_tab = self.frames.insert(tab_id, gpu);
        if let Some(old) = prev_latest {
            retire_frame_if_unique(old, cx);
        }
        if let Some(old) = prev_tab {
            retire_frame_if_unique(old, cx);
        }
        self.frame_seq = self.frame_seq.saturating_add(1);
        cx.notify();
    }
}

impl Default for BrowserStore {
    fn default() -> Self {
        Self::new()
    }
}

fn retire_frame_if_unique(frame: BrowserGpuFrame, cx: &mut gpui_kit::App) {
    if let BrowserGpuFrame::Image { image, .. } = frame
        && Arc::strong_count(&image) == 1
    {
        cx.drop_image(image, None);
    }
}

fn decode_payload_to_render_image(
    payload: BrowserFramePayload,
) -> Option<(Arc<RenderImage>, u32, u32)> {
    match payload {
        BrowserFramePayload::EncodedJpeg { bytes, .. } => {
            crate::widgets::decode_encoded_image_to_render_image(&bytes, ImageFormat::Jpeg).ok()
        }
        BrowserFramePayload::RawBgra {
            width,
            height,
            bytes,
            ..
        } => {
            // 单引用场景直接移交 `Vec<u8>` 所有权，避免逐帧 8–33 MiB 二次拷贝。
            let owned = Arc::try_unwrap(bytes).unwrap_or_else(|arc| (*arc).clone());
            let buf = RgbaImage::from_raw(width, height, owned)?;
            let render = Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buf), 1)));
            Some((render, width, height))
        }
        #[cfg(target_os = "macos")]
        BrowserFramePayload::MacIoSurface { .. } => None,
    }
}

/// 便捷从全局上下文读取只读 [`BrowserStore`] 引用。
pub fn browser_store(cx: &App) -> Option<&BrowserStore> {
    cx.try_global::<BrowserStoreHandle>().map(|h| h.0.read(cx))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};
    use zhuye_desktop_host::services::browser::BrowserEngineKind;
    use zhuye_desktop_host::services::browser::BrowserTabSnapshot;

    use super::*;

    #[gpui_kit::test]
    async fn browser_store_updates_snapshots_and_raw_bgra_frames(cx: &mut TestAppContext) {
        let store = cx.new(|_| BrowserStore::new());
        store.update(cx, |s, cx| {
            s.ingest_snapshot(
                BrowserWorkbenchSnapshot {
                    engine_kind: BrowserEngineKind::CefOsr,
                    running: true,
                    active_tab_id: Some(BrowserTabId::new("tab-1")),
                    tabs: vec![BrowserTabSnapshot {
                        tab_id: BrowserTabId::new("tab-1"),
                        session_id: Some("s1".into()),
                        url: "https://example.test".into(),
                        title: "Example".into(),
                        lifecycle: TabLifecycleState::Active,
                        lease: LeaseStateDto::AgentActive {
                            owner_session: "s1".into(),
                            action_label: "click e4".into(),
                            cursor_norm: Some((0.4, 0.5)),
                            acquired_at_ms: 10,
                        },
                        can_go_back: false,
                        can_go_forward: false,
                        loading: false,
                        engine_kind: BrowserEngineKind::CefOsr,
                        viewport: (1280, 800),
                    }],
                    downloads: Vec::new(),
                    cef_runtime: CefRuntimeStatus::default(),
                    playwright_cli: Default::default(),
                    message: None,
                    ime_bounds: None,
                },
                cx,
            );

            let bgra = vec![255u8; 4 * 4 * 4];
            s.ingest_frame(
                BrowserFramePayload::RawBgra {
                    tab_id: BrowserTabId::new("tab-1"),
                    width: 4,
                    height: 4,
                    scale_factor: 1.0,
                    bytes: Arc::new(bgra),
                },
                cx,
            );
        });

        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            assert!(s.compat_status().running);
            assert!(s.active_agent_lease().is_some());
            assert_eq!(s.frame_seq(), 1);
            let frame = s
                .frame_for_active()
                .expect("RawBgra 应异步转换为 RenderImage");
            assert_eq!(frame.dimensions(), (4, 4));
        });
    }

    #[gpui_kit::test]
    async fn closing_latest_tab_clears_stale_fallback_frame(cx: &mut TestAppContext) {
        let store = cx.new(|_| BrowserStore::new());
        let tab1 = BrowserTabSnapshot {
            tab_id: BrowserTabId::new("tab-1"),
            session_id: None,
            url: "https://one.test".into(),
            title: "One".into(),
            lifecycle: TabLifecycleState::Active,
            lease: LeaseStateDto::Idle,
            can_go_back: false,
            can_go_forward: false,
            loading: false,
            engine_kind: BrowserEngineKind::CefOsr,
            viewport: (800, 600),
        };
        let tab2 = BrowserTabSnapshot {
            tab_id: BrowserTabId::new("tab-2"),
            url: "https://two.test".into(),
            title: "Two".into(),
            ..tab1.clone()
        };
        let mk_snap = |tabs: Vec<BrowserTabSnapshot>, active: &str| BrowserWorkbenchSnapshot {
            engine_kind: BrowserEngineKind::CefOsr,
            running: true,
            active_tab_id: Some(BrowserTabId::new(active)),
            tabs,
            downloads: Vec::new(),
            cef_runtime: CefRuntimeStatus::default(),
            playwright_cli: Default::default(),
            message: None,
            ime_bounds: None,
        };

        store.update(cx, |s, cx| {
            s.ingest_snapshot(mk_snap(vec![tab1.clone(), tab2.clone()], "tab-2"), cx);
            let buf = RgbaImage::from_raw(2, 2, vec![128u8; 2 * 2 * 4]).unwrap();
            let img = Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buf), 1)));
            s.inject_test_frame(BrowserTabId::new("tab-2"), img, 2, 2, cx);
            assert!(s.frame_for_active().is_some());

            // 关闭最近渲染的 tab-2 后，即使 tab-1 仍存活，也不得回退展示 tab-2 的过期帧。
            s.ingest_snapshot(mk_snap(vec![tab1], "tab-1"), cx);
        });

        store.read_with(cx, |s, _| {
            assert!(s.latest_tab_id.is_none());
            assert!(s.latest_frame.is_none());
            assert!(s.frame_for_active().is_none());
        });
    }
}
