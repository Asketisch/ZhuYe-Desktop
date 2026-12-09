//! 受控浏览器实时画布控件（零 Base64 / macOS `IOSurface` 零拷贝直渲 + 归一化输入 & IME）。
//!
//! - 帧流事件驱动经 [`BrowserStore`] 异步推送（取消旧版 8ms 空转定时器）；
//! - macOS Sidecar 帧经 [`surface_mac`] 走 `gpui_kit::surface` 直接 Metal 纹理合成；
//! - 鼠标/滚轮/键盘/CJK IME 组合文本与缩放手势统一透传 [`browser::dispatch_input`]；
//! - 支持动态 DPR 视口自适应、Agent 驱动光标覆盖层与一键「Take Over / Stop」。

pub mod ime;
pub mod input;
pub mod live_preview;
#[cfg(target_os = "macos")]
pub mod surface_mac;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, ElementInputHandler, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, RenderImage, Styled, StyledImage, Window,
    canvas, div, img, px,
};
use zhuye_desktop_host::services::browser::{
    self, BrowserEngineKind, BrowserInputEvent, BrowserStatusDto, BrowserTabId, LeaseStateDto,
};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::{BrowserStoreHandle, browser_store};
use crate::theme::{RADIUS_MD, ThemeState};
use crate::ui::primitives::{ToastDispatch, tr};
use input::{ClickState, FrameRect, ImeBridgeState};

const RESIZE_MIN_INTERVAL: Duration = Duration::from_millis(180);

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
    device: BrowserDevicePreset,
    test_frame: Option<(Arc<RenderImage>, u32, u32)>,
    pub(super) click_state: Option<ClickState>,
    pub(super) frame_rect: Rc<Cell<FrameRect>>,
    pub(super) ime: ImeBridgeState,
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
            device: BrowserDevicePreset::Desktop,
            test_frame: None,
            click_state: None,
            frame_rect: Rc::new(Cell::new(FrameRect {
                left: 0.0,
                top: 0.0,
                width: 1280.0,
                height: 800.0,
            })),
            ime: ImeBridgeState::default(),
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
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::start(&a).await.map(Some) })
        });
    }

    pub fn stop_browser(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::stop(&a).await.map(Some) })
        });
    }

    pub fn refresh_status(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::status(&a).await.map(Some) })
        });
    }

    pub fn navigate(&mut self, url: String, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move { browser::navigate(&a, &url).await.map(Some) })
        });
    }

    /// 启动浏览器（若尚未运行）并立即导航至目标 URL。
    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move {
                let _ = browser::start(&a).await?;
                browser::navigate(&a, &url).await.map(Some)
            })
        });
    }
    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::back(&a).await.map(Some) })
        });
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::forward(&a).await.map(Some) })
        });
    }

    pub fn reload_page(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, |a| {
            Box::pin(async move { browser::reload(&a).await.map(Some) })
        });
    }

    pub fn open_new_tab(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move { browser::open_tab(&a, url.as_deref()).await.map(|_| None) })
        });
    }

    pub fn activate_tab(&mut self, tab_id: BrowserTabId, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move { browser::activate_tab(&a, &tab_id).await.map(|_| None) })
        });
    }

    pub fn close_tab(&mut self, tab_id: BrowserTabId, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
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

    pub fn install_cef_runtime(&mut self, cx: &mut Context<Self>) {
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move { browser::install_cef_runtime(&a, None).await.map(|_| None) })
        });
    }

    /// 弹出原生文件选择框导入本地离线 `.tar.xz`/`.tar.gz` CEF 扩展包。
    pub fn import_cef_archive(&mut self, cx: &mut Context<Self>) {
        let task = pick_files(false, tr("browser.selectOfflineArchive", cx), cx);
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = rt.agent.clone();
        let tokio_handle = rt.tokio_handle();
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let files = task.await;
            let Some(path) = files.into_iter().next() else {
                return;
            };
            let mapped = tokio_handle
                .spawn(async move {
                    browser::install_cef_runtime_from_archive(&agent, &path)
                        .await
                        .map(|_| ())
                })
                .await
                .unwrap_or_else(|err| Err(format!("导入扩展异常: {err}")));
            cx.update(|cx| {
                if let Some(ent) = weak.upgrade() {
                    ent.update(cx, |view, cx| {
                        view.last_error = mapped.err();
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// 按指定底层引擎偏好重启浏览器实例（CEF OSR 零拷贝 ↔ Chrome CDP）。
    pub fn switch_preferred_engine(
        &mut self,
        preferred: BrowserEngineKind,
        cx: &mut Context<Self>,
    ) {
        self.spawn_agent_cmd(cx, move |a| {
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
            cx.open_url(&url);
        } else {
            let msg = tr("browser.devtoolsUnavailable", cx);
            ToastDispatch::warn(cx, msg);
        }
    }

    pub fn set_device(&mut self, preset: BrowserDevicePreset, cx: &mut Context<Self>) {
        self.device = preset;
        let (w, h) = preset.viewport();
        self.last_viewport_sent = Some((w, h));
        self.spawn_agent_cmd(cx, move |a| {
            Box::pin(async move { browser::set_device(&a, w, h).await.map(Some) })
        });
    }

    fn maybe_sync_dynamic_viewport(&mut self, width_px: u32, height_px: u32, scale: f32, cx: &App) {
        if self.device != BrowserDevicePreset::Desktop || width_px < 160 || height_px < 120 {
            return;
        }
        let running = browser_store(cx).is_some_and(|s| s.workbench().running);
        if !running || self.last_resize_at.elapsed() < RESIZE_MIN_INTERVAL {
            return;
        }
        let need_update = self
            .last_viewport_sent
            .is_none_or(|(pw, ph)| pw.abs_diff(width_px) >= 16 || ph.abs_diff(height_px) >= 16);
        if !need_update {
            return;
        }
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.last_viewport_sent = Some((width_px, height_px));
        self.last_resize_at = Instant::now();
        let agent = rt.agent.clone();
        rt.spawn(async move {
            let _ =
                browser::set_viewport_with_scale(&agent, None, width_px, height_px, scale).await;
        });
    }

    fn spawn_agent_cmd<F>(&mut self, cx: &mut Context<Self>, op: F)
    where
        F: FnOnce(
                zhuye_desktop_host::state::MinimalAgent,
            ) -> std::pin::Pin<
                Box<
                    dyn std::future::Future<Output = Result<Option<BrowserStatusDto>, String>>
                        + Send,
                >,
            > + Send
            + 'static,
    {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = rt.agent.clone();
        let tokio_handle = rt.tokio_handle();
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let mapped = tokio_handle
                .spawn(async move { op(agent).await })
                .await
                .unwrap_or_else(|err| Err(format!("浏览器任务异常: {err}")));
            cx.update(|cx| {
                if let Some(entity) = weak.upgrade() {
                    entity.update(cx, |view, cx| match mapped {
                        Ok(Some(status)) => {
                            view.status = Some(status);
                            view.last_error = None;
                            cx.notify();
                        }
                        Ok(None) => view.last_error = None,
                        Err(err) => {
                            view.last_error = Some(err);
                            cx.notify();
                        }
                    });
                }
            });
        })
        .detach();
    }

    pub(super) fn dispatch_input(&self, event: BrowserInputEvent, cx: &App) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = rt.agent.clone();
        rt.spawn(async move {
            let _ = browser::dispatch_input(&agent, event).await;
        });
    }
}

impl Render for BrowserCanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let rect_cell = self.frame_rect.clone();
        let store_frame = browser_store(cx).and_then(|s| s.frame_for_active().cloned());
        let dims = store_frame
            .as_ref()
            .map(|f| f.dimensions())
            .or_else(|| self.test_frame.as_ref().map(|(_, w, h)| (*w, *h)))
            .unwrap_or((1280, 800));

        let active_lease = browser_store(cx)
            .and_then(|s| s.active_tab())
            .map(|t| t.lease.clone())
            .unwrap_or(LeaseStateDto::Idle);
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
                    move |bounds, window, cx| {
                        rect_cell.set(FrameRect::aspect_contain(bounds, dims.0, dims.1));
                        let bw = bounds.size.width.as_f32().max(0.0).round() as u32;
                        let bh = bounds.size.height.as_f32().max(0.0).round() as u32;
                        if let Some(ent) = weak.upgrade() {
                            ent.update(cx, |view, cx| {
                                view.maybe_sync_dynamic_viewport(bw, bh, scale_factor, cx);
                            });
                        }
                        if focus.is_focused(window) {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, canvas_ent),
                                cx,
                            );
                        }
                    },
                    move |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            );

        if let Some(gpu_frame) = store_frame.as_ref() {
            root = root.child(live_preview::render_browser_gpu_frame(gpu_frame));
        } else if let Some((frame, _, _)) = self.test_frame.as_ref() {
            root = root.child(
                img(frame.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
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
