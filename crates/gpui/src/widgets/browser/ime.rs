//! 受控浏览器画布对中文/CJK 系统输入法（IME Preedit / 候选框锚点 / 粘贴）的支持。

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{
    App, Bounds, Context, EntityInputHandler, KeyDownEvent, KeyUpEvent, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, UTF16Selection, Window, point, px, size,
};
use parking_lot::Mutex;
use tokio::sync::Notify;
use zhuye_desktop_host::services::browser::{self, BrowserInputEvent};

use crate::app::HostRuntime;

use super::BrowserCanvasView;
use super::input::{
    BrowserShortcut, cdp_button_name, encode_cdp_modifiers, key_down_to_cdp, key_up_to_cdp,
    match_browser_shortcut, normalized_gpui_point, track_click,
};

const MAX_BROWSER_INPUT_QUEUE: usize = 128;

/// 有界顺序输入派遣队列：合并连续 `MouseMove` 尾帧并复用到单条工作协程（免去每次移动 spawn）。
#[derive(Clone, Default)]
pub(super) struct BrowserInputQueue {
    inner: Arc<BrowserInputQueueInner>,
}

#[derive(Default)]
struct BrowserInputQueueInner {
    queue: Mutex<VecDeque<BrowserInputEvent>>,
    notify: Notify,
    worker_started: AtomicBool,
}

impl BrowserInputQueue {
    pub(super) fn enqueue(&self, event: BrowserInputEvent, cx: &App) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        {
            let mut q = self.inner.queue.lock();
            // 仅合并不带按压状态变化的连续移动帧；点击/按键严格 FIFO 保序入队。
            if matches!(event, BrowserInputEvent::MouseMove { .. })
                && let Some(last @ BrowserInputEvent::MouseMove { .. }) = q.back_mut()
            {
                *last = event;
                self.inner.notify.notify_one();
                return;
            }
            if q.len() >= MAX_BROWSER_INPUT_QUEUE {
                if let Some(pos) = q
                    .iter()
                    .position(|ev| matches!(ev, BrowserInputEvent::MouseMove { .. }))
                {
                    let _ = q.remove(pos);
                } else {
                    return;
                }
            }
            q.push_back(event);
        }
        if !self.inner.worker_started.swap(true, Ordering::AcqRel) {
            let inner = Arc::clone(&self.inner);
            let agent = rt.agent.clone();
            rt.spawn(async move {
                loop {
                    let next = inner.queue.lock().pop_front();
                    if let Some(ev) = next {
                        let _ = browser::dispatch_input(&agent, ev).await;
                    } else {
                        inner.notify.notified().await;
                    }
                }
            });
        }
        self.inner.notify.notify_one();
    }
}

impl BrowserCanvasView {
    pub(super) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let rect = self.frame_rect.get();
        let (x, y) = normalized_gpui_point(event.position, rect);
        self.ime.last_cursor_norm = (x, y);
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

    pub(super) fn handle_mouse_move(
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

    pub(super) fn handle_mouse_up(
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

    pub(super) fn handle_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sc) = match_browser_shortcut(event) {
            match sc {
                BrowserShortcut::Back => self.go_back(cx),
                BrowserShortcut::Forward => self.go_forward(cx),
                BrowserShortcut::Reload => self.reload_page(cx),
                BrowserShortcut::NewTab => self.open_new_tab(None, cx),
            }
            return;
        }
        self.dispatch_input(key_down_to_cdp(event), cx);
    }

    pub(super) fn handle_key_up(
        &mut self,
        event: &KeyUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_input(key_up_to_cdp(event), cx);
    }
}

impl EntityInputHandler for BrowserCanvasView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let utf16: Vec<u16> = self.ime.marked_text.encode_utf16().collect();
        if range_utf16.start > utf16.len() || range_utf16.end > utf16.len() {
            return None;
        }
        *adjusted_range = Some(range_utf16.clone());
        String::from_utf16(&utf16[range_utf16]).ok()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.ime.selected_utf16.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.ime.marked_range_utf16()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ime.marked_text.is_empty() {
            self.ime.clear();
            self.dispatch_input(BrowserInputEvent::ImeCancel, cx);
            window.notify_text_input_changed(&self.focus);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime.clear();
        if !new_text.is_empty() {
            self.dispatch_input(
                BrowserInputEvent::InsertText {
                    text: new_text.to_string(),
                },
                cx,
            );
        }
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime.set_marked(new_text, new_selected_range);
        if new_text.is_empty() {
            self.dispatch_input(BrowserInputEvent::ImeCancel, cx);
        } else {
            self.dispatch_input(
                BrowserInputEvent::ImeSetComposition {
                    text: new_text.to_string(),
                    cursor: self.ime.selected_utf16.end,
                },
                cx,
            );
        }
        window.notify_text_input_changed(&self.focus);
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let rect = self.frame_rect.get();
        if let Some(wb_bounds) = cx
            .try_global::<crate::stores::BrowserStoreHandle>()
            .and_then(|h| {
                let store = h.0.read(cx);
                let wb = store.workbench();
                let [bx, by, bw, bh] = wb.ime_bounds?;
                let (vw, vh) = wb
                    .tabs
                    .iter()
                    .find(|t| Some(&t.tab_id) == wb.active_tab_id.as_ref())
                    .map(|t| t.viewport)
                    .unwrap_or_else(|| self.last_viewport_sent.unwrap_or((1280, 800)));
                let sx = rect.width / f64::from(vw.max(1));
                let sy = rect.height / f64::from(vh.max(1));
                let px_x = (rect.left + f64::from(bx) * sx) as f32;
                let px_y = (rect.top + f64::from(by) * sy) as f32;
                let px_w = (f64::from(bw.max(2.0)) * sx) as f32;
                let px_h = (f64::from(bh.max(12.0)) * sy) as f32;
                Some(Bounds::new(
                    point(px(px_x), px(px_y)),
                    size(px(px_w), px(px_h)),
                ))
            })
        {
            return Some(wb_bounds);
        }
        let (nx, ny) = self.ime.last_cursor_norm;
        let x = (rect.left + rect.width * nx.clamp(0.0, 1.0)) as f32;
        let y = (rect.top + rect.height * ny.clamp(0.0, 1.0)) as f32;
        Some(Bounds::new(point(px(x), px(y)), size(px(2.0), px(20.0))))
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui_kit::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.ime.selected_utf16.end)
    }
}
