//! CEF OSR 离屏渲染回调：macOS `IOSurface` 零编解码拷贝 + 跨平台 SHM 三缓冲写环。

use std::os::raw::c_int;
#[cfg(all(target_os = "macos", feature = "cef-osr"))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

use cef::rc::Rc as _;
use cef::{
    AcceleratedPaintInfo, Browser, ImplRenderHandler, PaintElementType, Range, Rect, RenderHandler,
    ScreenInfo, WrapRenderHandler, wrap_render_handler,
};
use tokio::sync::mpsc::Sender;
use zhuye_browser_ipc::shm::{DEFAULT_SLOT_CAPACITY, ShmTripleBufferWriter};
use zhuye_browser_ipc::{BrowserTabId, FrameTransportHandle, SidecarToHost};

fn sanitize_scale(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor.max(1.0)
    } else {
        1.0
    }
}

/// 单个标签页共享的渲染视口尺寸与共享内存三缓冲写端。
pub struct TabRenderShared {
    /// 标签页 ID。
    pub tab_id: BrowserTabId,
    /// 发送至宿主 IPC 写泵。
    pub ipc_tx: Sender<SidecarToHost>,
    metrics: Mutex<(u32, u32, f32)>,
    wheel_rem: Mutex<(f64, f64)>,
    tab_slot: Option<u32>,
    #[cfg(all(target_os = "macos", feature = "cef-osr"))]
    mach_client: OnceLock<Arc<super::mach_surface::MachSurfaceClient>>,
    shm_path: Option<String>,
    shm_writer: Mutex<Option<ShmTripleBufferWriter>>,
    #[cfg(target_os = "macos")]
    scratch_bgra: Mutex<Vec<u8>>,
}

impl TabRenderShared {
    /// 构造标签页共享渲染状态并打开预先创建的 SHM 环。
    pub fn new(
        tab_id: BrowserTabId,
        width: u32,
        height: u32,
        scale_factor: f32,
        shm_path: Option<String>,
        tab_slot: Option<u32>,
        ipc_tx: Sender<SidecarToHost>,
    ) -> Arc<Self> {
        let writer = shm_path
            .as_deref()
            .and_then(|p| ShmTripleBufferWriter::open_or_create(p, DEFAULT_SLOT_CAPACITY).ok());
        Arc::new(Self {
            tab_id,
            ipc_tx,
            metrics: Mutex::new((width.max(1), height.max(1), sanitize_scale(scale_factor))),
            wheel_rem: Mutex::new((0.0, 0.0)),
            tab_slot,
            #[cfg(all(target_os = "macos", feature = "cef-osr"))]
            mach_client: OnceLock::new(),
            shm_path,
            shm_writer: Mutex::new(writer),
            #[cfg(target_os = "macos")]
            scratch_bgra: Mutex::new(Vec::new()),
        })
    }

    /// 绑定 macOS Mach 零拷贝发布客户端（每个标签仅初始化一次，热路径无锁读取）。
    #[cfg(all(target_os = "macos", feature = "cef-osr"))]
    pub fn set_mach_client(&self, client: Arc<super::mach_surface::MachSurfaceClient>) {
        let _ = self.mach_client.set(client);
    }

    /// 返回当前标签页关联的 Mach 槽位号（若有）。
    pub fn tab_slot(&self) -> Option<u32> {
        self.tab_slot
    }

    /// 累积触控板亚像素滚轮余量并返回对齐 CEF 方向（上/右为正）的整数步进。
    pub fn accumulate_wheel_delta(&self, dx: f64, dy: f64) -> (i32, i32) {
        if !dx.is_finite() || !dy.is_finite() {
            return (0, 0);
        }
        let clamp_i32 = |v: f64| v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        let Ok(mut rem) = self.wheel_rem.lock() else {
            return (-clamp_i32(dx), -clamp_i32(dy));
        };
        let tx = rem.0 + dx;
        let ty = rem.1 + dy;
        let ix = clamp_i32(tx);
        let iy = clamp_i32(ty);
        rem.0 = (tx - ix as f64).clamp(-1.0, 1.0);
        rem.1 = (ty - iy as f64).clamp(-1.0, 1.0);
        // CEF 滚轮正方向为向上/向右，与浏览面板向下正向约定相反，取反对齐网页滚动直觉。
        (-ix, -iy)
    }

    /// 更新逻辑像素尺寸与 DPR 缩放系数。
    pub fn set_metrics(&self, width: u32, height: u32, scale_factor: f32) {
        if let Ok(mut guard) = self.metrics.lock() {
            *guard = (width.max(1), height.max(1), sanitize_scale(scale_factor));
        }
    }

    /// 读取当前逻辑尺寸与 DPR。
    pub fn metrics(&self) -> (u32, u32, f32) {
        self.metrics.lock().map_or((1280, 800, 1.0), |g| *g)
    }

    /// 写入紧凑 BGRA8 帧至 SHM 三缓冲并通告宿主就绪。
    pub fn push_bgra_frame(&self, width: u32, height: u32, bgra: &[u8]) {
        if self.shm_path.is_none() {
            return;
        }
        let (_, _, scale_factor) = self.metrics();
        let Ok(mut guard) = self.shm_writer.lock() else {
            return;
        };
        let Some(writer) = guard.as_mut() else {
            return;
        };
        match writer.grow_and_write_bgra(width, height, scale_factor, bgra) {
            Ok(seq) => {
                let shm_path = writer.path().to_string_lossy().into_owned();
                let _ = self.ipc_tx.try_send(SidecarToHost::FrameReady {
                    tab_id: self.tab_id.clone(),
                    width,
                    height,
                    scale_factor,
                    transport: FrameTransportHandle::ShmTripleBuffer { shm_path, seq },
                });
            }
            Err(error) => {
                tracing::warn!(%error, width, height, "写入 CEF OSR 共享内存帧失败");
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn push_macos_iosurface(&self, info: &AcceleratedPaintInfo) {
        use cef::ColorType;
        use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};

        struct IoSurfaceLockGuard<'a>(&'a IOSurfaceRef);
        impl Drop for IoSurfaceLockGuard<'_> {
            fn drop(&mut self) {
                // Safety: 与成功返回的 `surface.lock(ReadOnly)` 严格配对。
                let _ = unsafe {
                    self.0
                        .unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut())
                };
            }
        }

        let ptr = info.shared_texture_io_surface;
        if ptr.is_null() {
            return;
        }
        #[cfg(feature = "cef-osr")]
        if let (Some(slot), Some(client)) = (self.tab_slot, self.mach_client.get()) {
            let (fallback_w, fallback_h, scale) = self.metrics();
            match client.publish_io_surface(slot, ptr, fallback_w, fallback_h, scale) {
                Ok(true) => return,
                Ok(false) => {}
                Err(err) => {
                    tracing::debug!(%err, tab_slot = slot, "Mach 零拷贝推送失败，回退 SHM");
                }
            }
        }
        // Safety: `on_accelerated_paint` 回调作用域内 Chromium 保证 `IOSurfaceRef` 句柄有效；
        // 加只读锁后由 RAII 守卫保障任何路径退出均解锁。
        let surface = unsafe { &*(ptr.cast::<IOSurfaceRef>()) };
        let rc = unsafe { surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut()) };
        if rc != 0 {
            return;
        }
        let _lock_guard = IoSurfaceLockGuard(surface);

        let width = surface.width();
        let height = surface.height();
        let stride = surface.bytes_per_row();
        let base = surface.base_address().as_ptr().cast::<u8>();
        if base.is_null() || width == 0 || height == 0 {
            return;
        }
        let Some(row_bytes) = width.checked_mul(4) else {
            return;
        };
        let Some(src_len) = stride.checked_mul(height) else {
            return;
        };
        let Some(total) = row_bytes.checked_mul(height) else {
            return;
        };
        let (Ok(w_u32), Ok(h_u32)) = (u32::try_from(width), u32::try_from(height)) else {
            return;
        };
        let alloc_size = surface.alloc_size();
        if stride < row_bytes || (alloc_size > 0 && src_len > alloc_size) {
            return;
        }

        const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
        const PIXEL_FORMAT_RGBA: u32 = u32::from_be_bytes(*b"RGBA");
        let need_swizzle = match (surface.pixel_format(), info.format) {
            (PIXEL_FORMAT_RGBA, _) => true,
            (PIXEL_FORMAT_BGRA, _) => false,
            (0, ColorType::RGBA_8888) => true,
            (0, ColorType::BGRA_8888) => false,
            (other, _) => {
                tracing::debug!(pixel_format = other, "不支持的 IOSurface 像素格式，跳过帧");
                return;
            }
        };
        // Safety: 已校验 `base` 非空、像素格式匹配、乘法未溢出、`stride >= row_bytes` 且未超出 `alloc_size`。
        let src = unsafe { std::slice::from_raw_parts(base, src_len) };
        if stride == row_bytes && !need_swizzle {
            self.push_bgra_frame(w_u32, h_u32, &src[..total]);
        } else if let Ok(mut scratch) = self.scratch_bgra.lock() {
            scratch.resize(total, 0);
            for y in 0..height {
                let s_row = &src[y * stride..y * stride + row_bytes];
                let d_row = &mut scratch[y * row_bytes..(y + 1) * row_bytes];
                if need_swizzle {
                    for (s, d) in s_row
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(d_row.as_chunks_mut::<4>().0)
                    {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = s[3];
                    }
                } else {
                    d_row.copy_from_slice(s_row);
                }
            }
            self.push_bgra_frame(w_u32, h_u32, &scratch[..total]);
        }
    }
}

wrap_render_handler! {
    // CEF `RenderHandler` 实现：向共享内存写入零 JPEG 压缩的 BGRA8 帧并透传 IME 光标矩形。
    struct ZhuyeRenderHandler {
        shared: Arc<TabRenderShared>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(r) = rect {
                let (w, h, _) = self.shared.metrics();
                r.x = 0;
                r.y = 0;
                r.width = w as c_int;
                r.height = h as c_int;
            }
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            screen_info: Option<&mut ScreenInfo>,
        ) -> c_int {
            if let Some(info) = screen_info {
                let (w, h, scale) = self.shared.metrics();
                info.device_scale_factor = scale;
                info.depth = 32;
                info.depth_per_component = 8;
                let r = Rect {
                    x: 0,
                    y: 0,
                    width: w as c_int,
                    height: h as c_int,
                };
                info.rect = r.clone();
                info.available_rect = r;
                return 1;
            }
            0
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            if type_ != PaintElementType::VIEW || buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let Some(len) = (width as usize)
                .checked_mul(height as usize)
                .and_then(|px| px.checked_mul(4))
            else {
                return;
            };
            // Safety: `on_paint` 保证 `buffer` 指向至少 `width * height * 4` 字节的连续 BGRA8 缓冲。
            let slice = unsafe { std::slice::from_raw_parts(buffer, len) };
            self.shared.push_bgra_frame(width as u32, height as u32, slice);
        }

        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            #[cfg(target_os = "macos")]
            if type_ == PaintElementType::VIEW
                && let Some(paint_info) = info
            {
                self.shared.push_macos_iosurface(paint_info);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (type_, info);
        }

        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            _selected_range: Option<&Range>,
            character_bounds: Option<&[Rect]>,
        ) {
            if let Some(bounds) = character_bounds.and_then(|arr| arr.last()) {
                let _ = self.shared.ipc_tx.try_send(SidecarToHost::ImeBoundsChanged {
                    tab_id: self.shared.tab_id.clone(),
                    x: bounds.x as f32,
                    y: bounds.y as f32,
                    width: bounds.width.max(1) as f32,
                    height: bounds.height.max(12) as f32,
                });
            }
        }
    }
}

/// 构造标签页的 `RenderHandler`。
pub fn build_render_handler(shared: Arc<TabRenderShared>) -> RenderHandler {
    ZhuyeRenderHandler::new(shared)
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;
    use zhuye_browser_ipc::BrowserTabId;

    use super::TabRenderShared;

    #[test]
    fn subpixel_wheel_deltas_accumulate_without_dropping_small_events() {
        let (tx, _rx) = mpsc::channel(16);
        let shared = TabRenderShared::new(BrowserTabId::new("w1"), 800, 600, 2.0, None, None, tx);
        let mut sum_y = 0i32;
        for _ in 0..10 {
            let (_dx, dy) = shared.accumulate_wheel_delta(0.0, 0.3);
            sum_y += dy;
        }
        // 10 * 0.3 = 3.0；取反后总步进应精确为 -3。
        assert_eq!(sum_y, -3);
    }
}
