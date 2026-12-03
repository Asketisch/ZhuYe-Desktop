//! 受控浏览器实时画布控件（零 Base64 直 decode JPEG -> BGRA `RenderImage`）。
//!
//! 帧流优化路径：
//! - `HostRuntime::latest_browser_jpeg` 以单槽最新覆盖方式接收 `browser_backend` 推送；
//! - `BrowserCanvasView` 仅比较 `browser_frame_seq` 序列号，通过后台线程池解码最新帧，
//!   中间积压旧帧自动丢弃；
//! - 鼠标按下/移动/抬起/滚轮与键盘事件经 `input.rs` 归一化到 `[0, 1]` 并直接派发至
//!   `zhuye_desktop_host::browser_backend::dispatch_input`。

pub mod input;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent,
    KeyUpEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement as _,
    Render, RenderImage, ScrollEvent, Styled, StyledImage, Task, Window, canvas, div, img, px,
};
use image::ImageFormat;
use zhuye_desktop_host::browser_backend::input::BrowserInputEvent;
use zhuye_desktop_host::browser_backend::{self, BrowserStatusDto};

use crate::app::HostRuntime;
use crate::theme::{RADIUS_MD, ThemeState};
use input::{
    ClickState, FrameRect, cdp_button_name, encode_cdp_modifiers, key_down_to_cdp, key_up_to_cdp,
    normalized_gpui_point, track_click,
};

/// 帧序列轮询间隔（8ms = 120Hz 检查原子计数器，无新帧仅读一次 atomic）。
const FRAME_POLL_INTERVAL: Duration = Duration::from_millis(8);

/// 浏览器设备模拟预设档位（对齐 `useBrowserDockController.ts`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserDevicePreset {
    #[default]
    Desktop,
    Tablet,
    Phone,
}

impl BrowserDevicePreset {
    /// 对应页面视口宽度/高度（0/0 为复位，但预设均按桌面/平板/手机映射）。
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
    focus: FocusHandle,
    started_at: Instant,
    status: Option<BrowserStatusDto>,
    last_error: Option<String>,
    device: BrowserDevicePreset,
    current_frame: Option<(Arc<RenderImage>, u32, u32)>,
    rendered_seq: u64,
    decoding: bool,
    click_state: Option<ClickState>,
    frame_rect: Rc<Cell<FrameRect>>,
    _poller: Option<Task<()>>,
    _decode_task: Option<Task<()>>,
}

impl Focusable for BrowserCanvasView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BrowserCanvasView {
    /// 构建受控浏览器画布；若宿主机运行时已挂载则自动启动帧流检查泵。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            focus: cx.focus_handle(),
            started_at: Instant::now(),
            status: None,
            last_error: None,
            device: BrowserDevicePreset::Desktop,
            current_frame: None,
            rendered_seq: 0,
            decoding: false,
            click_state: None,
            frame_rect: Rc::new(Cell::new(FrameRect {
                left: 0.0,
                top: 0.0,
                width: 1280.0,
                height: 800.0,
            })),
            _poller: None,
            _decode_task: None,
        };
        if cx.try_global::<HostRuntime>().is_some() {
            this.start_frame_poller(cx);
        }
        this
    }

    pub fn status(&self) -> Option<&BrowserStatusDto> {
        self.status.as_ref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn device(&self) -> BrowserDevicePreset {
        self.device
    }

    pub fn has_frame(&self) -> bool {
        self.current_frame.is_some()
    }

    /// 显式注入编码帧（供测试或离线快照验证直接解码路径）。
    pub fn ingest_encoded_frame(&mut self, data_or_jpeg_b64: &str, cx: &mut Context<Self>) {
        if let Ok((bytes, format)) = super::decode_image_data_url(data_or_jpeg_b64)
            && let Ok(decoded) = super::decode_encoded_image_to_render_image(&bytes, format)
        {
            self.current_frame = Some(decoded);
            cx.notify();
        }
    }

    /// 启动浏览器实例与 CDP 帧流。
    pub fn start_browser(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::start(&agent).await })
        });
    }

    /// 停止浏览器面板帧流并回收由应用拉起的实例。
    pub fn stop_browser(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::stop(&agent).await })
        });
    }

    /// 刷新当前浏览器页面状态。
    pub fn refresh_status(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::status(&agent).await })
        });
    }

    /// 导航至目标 URL。
    pub fn navigate(&mut self, url: String, cx: &mut Context<Self>) {
        self.run_host_command(cx, move |agent| {
            Box::pin(async move { browser_backend::navigate(&agent, &url).await })
        });
    }

    /// 后退一步。
    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::back(&agent).await })
        });
    }

    /// 前进一步。
    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::forward(&agent).await })
        });
    }

    /// 重载当前页面。
    pub fn reload_page(&mut self, cx: &mut Context<Self>) {
        self.run_host_command(cx, |agent| {
            Box::pin(async move { browser_backend::reload(&agent).await })
        });
    }

    /// 切换设备模拟尺寸并在运行中立即应用到 CDP。
    pub fn set_device(&mut self, preset: BrowserDevicePreset, cx: &mut Context<Self>) {
        self.device = preset;
        let (w, h) = preset.viewport();
        self.run_host_command(cx, move |agent| {
            Box::pin(async move { browser_backend::set_device(&agent, w, h).await })
        });
    }

    fn run_host_command<F>(&mut self, cx: &mut Context<Self>, op: F)
    where
        F: FnOnce(
                zhuye_desktop_host::state::MinimalAgent,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = Result<BrowserStatusDto, String>> + Send>,
            > + Send
            + 'static,
    {
        let Some(rt) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let agent = rt.agent.clone();
        let tokio_handle = rt.tokio.handle().clone();
        let weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = tokio_handle.spawn(async move { op(agent).await }).await;
            let mapped = match result {
                Ok(res) => res,
                Err(err) => Err(format!("浏览器命令任务异常: {err}")),
            };
            cx.update(|cx| {
                if let Some(entity) = weak.upgrade() {
                    entity.update(cx, |view, cx| {
                        match mapped {
                            Ok(status) => {
                                view.status = Some(status);
                                view.last_error = None;
                            }
                            Err(err) => {
                                view.last_error = Some(err);
                            }
                        }
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn dispatch_input(&self, event: BrowserInputEvent, cx: &App) {
        let Some(rt) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let agent = rt.agent.clone();
        rt.tokio.spawn(async move {
            let _ = browser_backend::dispatch_input(&agent, event).await;
        });
    }

    fn start_frame_poller(&mut self, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self._poller = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor().timer(FRAME_POLL_INTERVAL).await;
                let keep = cx.update(|cx| {
                    let Some(rt) = cx.try_global::<HostRuntime>() else {
                        return false;
                    };
                    let seq = rt.browser_frame_seq.load(Ordering::Acquire);
                    let raw = if let Some(entity) = weak.upgrade() {
                        let should_decode = {
                            let view = entity.read(cx);
                            seq > view.rendered_seq && !view.decoding
                        };
                        if should_decode {
                            rt.latest_browser_jpeg.lock().clone()
                        } else {
                            None
                        }
                    } else {
                        return false;
                    };
                    if let (Some(entity), Some(encoded)) = (weak.upgrade(), raw) {
                        entity.update(cx, |view, cx| {
                            view.schedule_frame_decode(seq, encoded, cx);
                        });
                    }
                    weak.upgrade().is_some()
                });
                if !keep {
                    break;
                }
            }
        }));
    }

    fn schedule_frame_decode(&mut self, seq: u64, encoded: String, cx: &mut Context<Self>) {
        self.decoding = true;
        let weak = cx.weak_entity();
        self._decode_task = Some(cx.spawn(async move |_, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let (bytes, fmt) = super::decode_image_data_url(&encoded)
                        .ok()
                        .unwrap_or((Vec::new(), ImageFormat::Jpeg));
                    if bytes.is_empty() {
                        return None;
                    }
                    super::decode_encoded_image_to_render_image(&bytes, fmt).ok()
                })
                .await;
            cx.update(|cx| {
                if let Some(entity) = weak.upgrade() {
                    entity.update(cx, |view, cx| {
                        view.decoding = false;
                        view.rendered_seq = view.rendered_seq.max(seq);
                        if let Some(frame) = decoded {
                            view.current_frame = Some(frame);
                            cx.notify();
                        }
                    });
                }
            });
        }));
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let rect = self.frame_rect.get();
        let (x, y) = normalized_gpui_point(event.position, rect);
        let now_ms = self.started_at.elapsed().as_millis() as u64;
        let (count, next_state) = track_click(self.click_state, now_ms, x, y);
        self.click_state = Some(next_state);
        self.dispatch_input(
            BrowserInputEvent::MouseDown {
                x,
                y,
                button: cdp_button_name(event.button),
                click_count: count,
                modifiers: encode_cdp_modifiers(event.modifiers),
            },
            cx,
        );
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = normalized_gpui_point(event.position, self.frame_rect.get());
        self.dispatch_input(
            BrowserInputEvent::MouseMove {
                x,
                y,
                modifiers: encode_cdp_modifiers(event.modifiers),
            },
            cx,
        );
    }

    fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = normalized_gpui_point(event.position, self.frame_rect.get());
        let count = self.click_state.map_or(1, |s| s.count);
        self.dispatch_input(
            BrowserInputEvent::MouseUp {
                x,
                y,
                button: cdp_button_name(event.button),
                click_count: count,
                modifiers: encode_cdp_modifiers(event.modifiers),
            },
            cx,
        );
    }

    fn handle_wheel(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = normalized_gpui_point(event.position, self.frame_rect.get());
        let delta = event.delta.pixel_delta(px(16.0));
        self.dispatch_input(
            BrowserInputEvent::MouseWheel {
                x,
                y,
                delta_x: -f64::from(delta.x.as_f32()),
                delta_y: -f64::from(delta.y.as_f32()),
                modifiers: encode_cdp_modifiers(event.modifiers),
            },
            cx,
        );
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_input(key_down_to_cdp(event), cx);
    }

    fn handle_key_up(&mut self, event: &KeyUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_input(key_up_to_cdp(event), cx);
    }
}

impl Render for BrowserCanvasView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let rect_cell = self.frame_rect.clone();
        let dims = self
            .current_frame
            .as_ref()
            .map_or((1280u32, 800u32), |(_, w, h)| (*w, *h));

        let mut root = div()
            .id("zhuye-browser-canvas")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .rounded(px(RADIUS_MD))
            .bg(theme.bg_2)
            .border_1()
            .border_color(theme.line)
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
                    move |bounds, _, _| {
                        rect_cell.set(FrameRect::aspect_contain(bounds, dims.0, dims.1));
                    },
                    move |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            );

        if let Some((frame, _, _)) = self.current_frame.as_ref() {
            root = root.child(
                img(frame.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        root
    }
}
