//! 受控浏览器实时画布控件（零 Base64 / macOS `IOSurface` 零拷贝直渲 + 归一化输入 & IME）。
//!
//! - 帧流事件驱动经 [`BrowserStore`] 异步推送（取消旧版 8ms 空转定时器）；
//! - macOS Sidecar 帧经 [`surface_mac`] 走 `gpui_kit::surface` 直接 Metal 纹理合成；
//! - 鼠标/滚轮/键盘/CJK IME 组合文本与缩放手势统一透传 [`browser::dispatch_input`]；
//! - 支持动态 DPR 视口自适应、Agent 驱动光标覆盖层与一键「Take Over / Stop」。

pub mod dyn_texture;
pub mod ime;
pub mod input;
mod input_queue;
pub mod live_preview;
#[cfg(target_os = "macos")]
pub mod surface_mac;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{
    App, Context, ElementInputHandler, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, Styled, StyledImage, Window,
    canvas, div, img, px,
};
use zhuye_desktop_host::services::browser::{
    self, BrowserEngineKind, BrowserInputEvent, BrowserStatusDto, BrowserTabId, LeaseStateDto,
};

use crate::stores::{BrowserGpuFrame, BrowserStoreHandle, browser_store};
use crate::theme::{RADIUS_MD, ThemeState};
use crate::ui::primitives::{ToastDispatch, tr};
use input::{ClickState, FrameRect, ImeBridgeState};

/// 浏览器设备模拟预设档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserDevicePreset {
    #[default]
    Desktop,
    Tablet,
    Phone,
}

impl BrowserDevicePreset {
    /// 对应页面视口宽度/高度。
    pub const fn viewport(self) -> (u32, u32) {
        match self {
            Self::Desktop => (1280, 800),
            Self::Tablet => (768, 1024),
            Self::Phone => (390, 844),
        }
    }
}

/// 浏览器交互画布实体（可嵌入 `BrowserDock` 或全屏 `/browser` 视图）。
pub struct BrowserCanvasView {
    pub(super) focus: FocusHandle,
    pub(super) started_at: Instant,
    status: Option<BrowserStatusDto>,
    last_error: Option<String>,
    pending_action: Option<String>,
    device: BrowserDevicePreset,
    test_frame: Option<(Arc<RenderImage>, u32, u32)>,
    dyn_frame: dyn_texture::DynamicFrameSlot,
    pub(super) click_state: Option<ClickState>,
    pub(super) frame_rect: Rc<Cell<FrameRect>>,
    pub(super) ime: ImeBridgeState,
    input_queue: input_queue::BrowserInputQueue,
    last_viewport_sent: Option<(u32, u32)>,
    last_resize_at: Instant,
}

impl Focusable for BrowserCanvasView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BrowserCanvasView {
    /// 构建受控浏览器画布并订阅全局 [`BrowserStoreHandle`]。
    pub fn new(cx: &mut Context<Self>) -> Self {
        if let Some(store_handle) = cx.try_global::<BrowserStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store_handle, |_, _, cx| cx.notify()).detach();
        }
        Self {
            focus: cx.focus_handle(),
            started_at: Instant::now(),
            status: None,
            last_error: None,
            pending_action: None,
            device: BrowserDevicePreset::Desktop,
            test_frame: None,
            dyn_frame: dyn_texture::DynamicFrameSlot::default(),
            click_state: None,
            frame_rect: Rc::new(Cell::new(FrameRect {
                left: 0.0,
                top: 0.0,
                width: 1280.0,
                height: 800.0,
            })),
            ime: ImeBridgeState::default(),
            input_queue: input_queue::BrowserInputQueue::default(),
            last_viewport_sent: None,
            last_resize_at: Instant::now(),
        }
    }

    pub fn status(&self) -> Option<&BrowserStatusDto> {
        self.status.as_ref()
    }

    /// 优先从全局 [`BrowserStore`] 推导当前最新状态快照。
    pub fn status_snapshot(&self, cx: &App) -> Option<BrowserStatusDto> {
        if let Some(store) = browser_store(cx) {
            let compat = store.compat_status();
            if compat.running || !store.workbench().tabs.is_empty() {
                return Some(compat);
            }
        }
        self.status.clone()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn pending_action(&self) -> Option<&str> {
        self.pending_action.as_deref()
    }

    pub fn clear_last_error(&mut self, cx: &mut Context<Self>) {
        if self.last_error.take().is_some() {
            cx.notify();
        }
    }

    pub fn device(&self) -> BrowserDevicePreset {
        self.device
    }

    pub fn has_frame(&self) -> bool {
        self.test_frame.is_some()
    }

    /// 检查全局 Store 或测试帧是否存在可显示画面。
    pub fn has_any_frame(&self, cx: &App) -> bool {
        self.test_frame.is_some()
            || browser_store(cx)
                .and_then(|s| s.frame_for_active())
                .is_some()
    }

    /// 显式注入编码帧（供测试或离线快照验证直接解码路径）。
    pub fn ingest_encoded_frame(&mut self, data_or_jpeg_b64: &str, cx: &mut Context<Self>) {
        if let Ok((bytes, format)) = super::decode_image_data_url(data_or_jpeg_b64)
            && let Ok(decoded) = super::decode_encoded_image_to_render_image(&bytes, format)
        {
            self.test_frame = Some(decoded);
            cx.notify();
        }
    }

    pub fn start_browser(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(Some(String::new()), cx, |a| {
            Box::pin(async move { browser::start(&a).await.map(Some) })
        });
    }

    pub fn stop_browser(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(None, cx, |a| {
            Box::pin(async move { browser::stop(&a).await.map(Some) })
        });
    }

    pub fn refresh_status(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(None, cx, |a| {
            Box::pin(async move { browser::status(&a).await.map(Some) })
        });
    }

    pub fn navigate(&mut self, url: String, cx: &mut Context<Self>) {
        let label = url.clone();
        self.spawn_agent_cmd(Some(label), cx, move |a| {
            Box::pin(async move { browser::navigate(&a, &url).await.map(Some) })
        });
    }

    /// 启动浏览器（若尚未运行）并立即导航至目标 URL。
    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        let label = url.clone();
        self.spawn_agent_cmd(Some(label), cx, move |a| {
            Box::pin(async move {
                let _ = browser::start(&a).await?;
                browser::navigate(&a, &url).await.map(Some)
            })
        });
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(Some(String::new()), cx, |a| {
            Box::pin(async move { browser::back(&a).await.map(Some) })
        });
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(Some(String::new()), cx, |a| {
            Box::pin(async move { browser::forward(&a).await.map(Some) })
        });
    }

    pub fn reload_page(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(Some(String::new()), cx, |a| {
            Box::pin(async move { browser::reload(&a).await.map(Some) })
        });
    }

    pub fn stop_loading(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(None, cx, |a| {
            Box::pin(async move { browser::stop_loading(&a).await.map(Some) })
        });
    }

    pub fn open_new_tab(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(url.clone(), cx, move |a| {
            Box::pin(async move { browser::open_tab(&a, url.as_deref()).await.map(|_| None) })
        });
    }

    pub fn activate_tab(&mut self, tab_id: BrowserTabId, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(None, cx, move |a| {
            Box::pin(async move { browser::activate_tab(&a, &tab_id).await.map(|_| None) })
        });
    }

    pub fn close_tab(&mut self, tab_id: BrowserTabId, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(None, cx, move |a| {
            Box::pin(async move { browser::close_tab(&a, &tab_id).await.map(|_| None) })
        });
    }

    pub fn take_over(&mut self, cx: &mut Context<Self>) {
        live_preview::trigger_takeover(cx);
    }

    pub fn release_takeover(&mut self, cx: &mut Context<Self>) {
        live_preview::trigger_release_takeover(cx);
    }

    pub fn stop_agent(&mut self, cx: &mut Context<Self>) {
        live_preview::trigger_stop_agent(cx);
    }

    /// 按指定底层引擎偏好重启浏览器实例（CEF OSR 零拷贝 ↔ Chrome CDP）。
    pub fn switch_preferred_engine(
        &mut self,
        preferred: BrowserEngineKind,
        cx: &mut Context<Self>,
    ) {
        self.spawn_agent_cmd(Some(String::new()), cx, move |a| {
            Box::pin(async move {
                browser::restart_with_preferred_engine(&a, preferred)
                    .await
                    .map(|_| None)
            })
        });
    }

    /// 在默认浏览器打开当前受控页的 Chrome DevTools 调试视图。
    pub fn open_devtools(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = browser::devtools_inspect_url() {
            crate::os::open_safe_external_url(&url, cx);
        } else {
            let msg = tr("browser.devtoolsUnavailable", cx);
            ToastDispatch::warn(cx, msg);
        }
    }

    pub fn set_device(&mut self, preset: BrowserDevicePreset, cx: &mut Context<Self>) {
        self.device = preset;
        let (w, h) = preset.viewport();
        self.last_viewport_sent = Some((w, h));
        self.spawn_agent_cmd(None, cx, move |a| {
            Box::pin(async move { browser::set_device(&a, w, h).await.map(Some) })
        });
    }

    pub(super) fn dispatch_input(&self, event: BrowserInputEvent, cx: &App) {
        self.input_queue.enqueue(event, cx);
    }
}

impl Render for BrowserCanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let rect_cell = self.frame_rect.clone();
        let (store_frame, frame_seq) = browser_store(cx)
            .map(|s| (s.frame_for_active().cloned(), s.frame_seq()))
            .unwrap_or((None, 0));
        let dims = store_frame
            .as_ref()
            .map(|f| f.dimensions())
            .or_else(|| self.test_frame.as_ref().map(|(_, w, h)| (*w, *h)))
            .unwrap_or((1280, 800));

        let active_tab = browser_store(cx).and_then(|s| s.active_tab().cloned());
        let active_lease = active_tab
            .as_ref()
            .map(|t| t.lease.clone())
            .unwrap_or(LeaseStateDto::Idle);
        let active_url = active_tab.as_ref().map(|t| t.url.clone());
        let tab_loading = active_tab.as_ref().is_some_and(|t| t.loading);
        let is_agent = matches!(active_lease, LeaseStateDto::AgentActive { .. });
        let is_takeover = matches!(active_lease, LeaseStateDto::UserTakeover { .. });

        let border_col = if is_agent {
            theme.accent_line
        } else if is_takeover {
            theme.warn
        } else {
            theme.line
        };

        let weak = cx.weak_entity();
        let focus = self.focus.clone();
        let canvas_ent: Entity<Self> = cx.entity();
        let scale_factor = window.scale_factor();

        let mut root = div()
            .id("zhuye-browser-canvas")
            .debug_selector(|| "zhuye-browser-canvas".into())
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .rounded(px(RADIUS_MD))
            .bg(theme.bg_2)
            .border_1()
            .border_color(border_col)
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::handle_mouse_down),
            )
            .on_mouse_down(
                gpui_kit::MouseButton::Right,
                cx.listener(Self::handle_mouse_down),
            )
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(Self::handle_mouse_up),
            )
            .on_mouse_up(
                gpui_kit::MouseButton::Right,
                cx.listener(Self::handle_mouse_up),
            )
            .on_scroll(cx.listener(Self::handle_wheel))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_key_up(cx.listener(Self::handle_key_up))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        rect_cell.set(FrameRect::aspect_contain(bounds, dims.0, dims.1));
                        let bw = bounds.size.width.as_f32().max(0.0).round() as u32;
                        let bh = bounds.size.height.as_f32().max(0.0).round() as u32;
                        if let Some(ent) = weak.upgrade() {
                            ent.update(cx, |view, cx| {
                                view.maybe_sync_dynamic_viewport(bw, bh, scale_factor, cx);
                            });
                        }
                    },
                    move |bounds, (), window, cx| {
                        // 修复原因/依据：gpui-fast 要求 window.handle_input 必须在 paint 阶段调用，否则聚焦重绘直接 panic。
                        if focus.is_focused(window) {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, canvas_ent),
                                cx,
                            );
                        }
                    },
                )
                .absolute()
                .size_full(),
            );

        if let Some(gpu_frame) = store_frame.as_ref() {
            let child_el = match gpu_frame {
                BrowserGpuFrame::Image {
                    image,
                    width,
                    height,
                } => {
                    if let Some(tex) = self
                        .dyn_frame
                        .sync_image(window, frame_seq, *width, *height, image)
                    {
                        dyn_texture::render_dynamic_frame_element(tex, *width, *height)
                    } else {
                        live_preview::render_browser_gpu_frame(gpu_frame)
                    }
                }
                #[cfg(target_os = "macos")]
                BrowserGpuFrame::MacSurface { .. } => {
                    self.dyn_frame.clear();
                    live_preview::render_browser_gpu_frame(gpu_frame)
                }
            };
            root = root.child(child_el);
        } else {
            self.dyn_frame.clear();
            if let Some((frame, _, _)) = self.test_frame.as_ref() {
                root = root.child(
                    img(frame.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            }
        }
        let has_frame = store_frame.is_some() || self.test_frame.is_some();
        if let Some(status_layer) = live_preview::render_canvas_status_layer(
            has_frame,
            self.pending_action.as_deref(),
            active_url.as_deref(),
            tab_loading,
            &theme,
            cx,
        ) {
            root = root.child(status_layer);
        }

        for layer in live_preview::render_canvas_lease_overlay(
            &active_lease,
            self.frame_rect.get(),
            &theme,
            cx,
        ) {
            root = root.child(layer);
        }

        root
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
