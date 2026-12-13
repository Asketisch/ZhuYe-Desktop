//! GPU 原生交互终端（`alacritty_terminal` + `portable-pty` + `gpui::Element`）。
//!
//! 特性：
//! - 零 `xterm.js` / 零 JSON Base64 往返：`portable-pty` 后台读取到的原始 PTY 字节流
//!   经内存无界队列与 8ms/120Hz 批量合批直接喂入 `vte::ansi::Processor`；
//! - 自研 [`TerminalCanvasElement`] 合并单元格背景矩形并直出 GPU 整形字形；
//! - 支持选区拖拽复制（`Copy` 动作）、括号粘贴（`Paste` 动作）、滚轮历史回溯、
//!   自适应尺寸同步到 `pty_resize`，以及测试期确定性 `new_headless` / `feed_bytes`。

pub mod color;
pub mod element;
pub mod snapshot;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as TermPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use gpui_kit::{
    App, ClipboardItem, Context, ElementId, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Render, ScrollEvent, Styled, Task, Window, div, px,
};
use parking_lot::Mutex;
use uuid::Uuid;
use zhuye_desktop_host::services::pty::{PtyEvent, pty_close, pty_resize, pty_start, pty_write};

use crate::os::actions::{Copy, Paste};
use crate::theme::{RADIUS_MD, ThemeState};
use color::{encode_key_event, encode_mouse_sgr, wrap_paste_bytes};
use element::{TerminalCanvasElement, TerminalLayoutSnapshot};

const PTY_POLL_INTERVAL: Duration = Duration::from_millis(8);
const PTY_MAX_BATCH_BYTES: usize = 64 * 1024;

/// `alacritty_terminal` 事件代理（将窗口标题与设备响应回写至 PTY）。
#[derive(Clone)]
pub struct TerminalEventProxy {
    pty_id: Option<String>,
    title_tx: Sender<String>,
}

impl TerminalEventProxy {
    fn new(pty_id: Option<String>, title_tx: Sender<String>) -> Self {
        Self { pty_id, title_tx }
    }
}

impl EventListener for TerminalEventProxy {
    fn send_event(&self, event: TermEvent) {
        match event {
            TermEvent::PtyWrite(text) => {
                if let Some(id) = self.pty_id.as_deref() {
                    let _ = pty_write(id, text.as_bytes());
                }
            }
            TermEvent::Title(title) => {
                let _ = self.title_tx.send(title);
            }
            TermEvent::ResetTitle => {
                let _ = self.title_tx.send(String::new());
            }
            _ => {}
        }
    }
}

/// 终端逻辑尺寸描述符（实现 `alacritty_terminal::grid::Dimensions`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for TerminalSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// GPU 原生终端实体视图。
pub struct TerminalView {
    id: String,
    pty_id: Option<String>,
    focus: FocusHandle,
    term: Arc<Mutex<Term<TerminalEventProxy>>>,
    processor: Processor,
    layout: Rc<Cell<TerminalLayoutSnapshot>>,
    title: Option<String>,
    title_rx: Receiver<String>,
    exited: bool,
    selecting: bool,
    _pty_pump: Option<Task<()>>,
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        if let Some(id) = self.pty_id.take() {
            let _ = pty_close(&id);
        }
    }
}

impl TerminalView {
    /// 构造无 PTY 子进程的确定性无头终端（用于单元测试与无头界面测试）。
    pub fn new_headless(cols: usize, rows: usize, cx: &mut Context<Self>) -> Self {
        Self::build_inner(None, None, cols.max(2), rows.max(1), cx)
    }

    /// 构造并拉起真实 OS Shell PTY 的交互式终端。
    pub fn new_pty(workspace: PathBuf, cx: &mut Context<Self>) -> Self {
        let id = Uuid::new_v4().to_string();
        Self::build_inner(Some(id), Some(workspace), 80, 24, cx)
    }

    fn build_inner(
        pty_id: Option<String>,
        workspace: Option<PathBuf>,
        cols: usize,
        rows: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        let (title_tx, title_rx) = channel();
        let proxy = TerminalEventProxy::new(pty_id.clone(), title_tx);
        let config = Config {
            scrolling_history: 5000,
            ..Default::default()
        };
        let term_size = TerminalSize { cols, rows };
        let term = Arc::new(Mutex::new(Term::new(config, &term_size, proxy)));
        let id = pty_id
            .clone()
            .unwrap_or_else(|| "headless-term".to_string());

        let mut this = Self {
            id,
            pty_id: pty_id.clone(),
            focus: cx.focus_handle(),
            term,
            processor: Processor::new(),
            layout: Rc::new(Cell::new(TerminalLayoutSnapshot {
                cols,
                rows,
                ..Default::default()
            })),
            title: None,
            title_rx,
            exited: false,
            selecting: false,
            _pty_pump: None,
        };

        if let (Some(pid), Some(ws)) = (pty_id, workspace) {
            let (tx, rx) = unbounded_channel::<PtyEvent>();
            match pty_start(&ws, pid.clone(), cols as u16, rows as u16, move |ev| {
                let _ = tx.send(ev);
            }) {
                Ok(()) => this.start_pty_pump(rx, cx),
                Err(err) => {
                    this.feed_bytes(format!("\r\n[PTY 启动失败: {err}]\r\n").as_bytes(), cx);
                    this.exited = true;
                }
            }
        }
        this
    }

    /// 将原始 ANSI/VT 字节流直接喂入内部 `Term` 并触发重绘。
    pub fn feed_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if bytes.is_empty() {
            return;
        }
        {
            let mut term = self.term.lock();
            self.processor.advance(&mut *term, bytes);
        }
        while let Ok(next_title) = self.title_rx.try_recv() {
            self.title = if next_title.is_empty() {
                None
            } else {
                Some(next_title)
            };
        }
        cx.notify();
    }

    /// 调整终端栅格尺寸；若关联了活的 PTY 则同步通知宿主机 `pty_resize`。
    pub fn resize_grid(&mut self, cols: usize, rows: usize, cx: &mut Context<Self>) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        {
            let mut term = self.term.lock();
            if term.columns() == cols && term.screen_lines() == rows {
                return;
            }
            term.resize(TerminalSize { cols, rows });
        }
        if let Some(pid) = self.pty_id.as_deref()
            && !self.exited
        {
            let _ = pty_resize(pid, cols as u16, rows as u16);
        }
        cx.notify();
    }

    /// 写入原始用户输入至 PTY。
    pub fn write_input(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.exited {
            return;
        }
        if let Some(pid) = self.pty_id.as_deref() {
            let _ = pty_write(pid, bytes);
        }
    }

    /// 主动清空回滚与当前屏幕内容（保留外壳提示）。
    pub fn clear_screen(&mut self, cx: &mut Context<Self>) {
        self.feed_bytes(b"\x1b[2J\x1b[3J\x1b[H", cx);
    }

    /// 查询当前尺寸（cols, rows）。
    pub fn dimensions(&self) -> (usize, usize) {
        let term = self.term.lock();
        (term.columns(), term.screen_lines())
    }

    /// 提取指定或全部可见文本，便于校验渲染内容与剪贴板复制。
    pub fn selection_or_visible_text(&self, only_selection: bool) -> String {
        let term = self.term.lock();
        if let Some(sel) = term.selection_to_string() {
            return sel;
        }
        if only_selection {
            return String::new();
        }
        let start = TermPoint::new(Line(0), Column(0));
        let end = TermPoint::new(
            Line(term.screen_lines().saturating_sub(1) as i32),
            Column(term.columns().saturating_sub(1)),
        );
        term.bounds_to_string(start, end)
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn is_exited(&self) -> bool {
        self.exited
    }

    fn start_pty_pump(&mut self, mut rx: UnboundedReceiver<PtyEvent>, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        self._pty_pump = Some(cx.spawn(async move |_, cx| {
            let mut batch = Vec::with_capacity(4096);
            loop {
                // 事件驱动阻塞等待首包 PTY 输出（终端空闲期 0Hz 零唤醒）。
                let Some(first) = rx.recv().await else {
                    break;
                };
                batch.clear();
                let mut saw_exit = false;
                match first {
                    PtyEvent::Output { data, .. } => batch.extend_from_slice(&data),
                    PtyEvent::Exit { .. } => saw_exit = true,
                }
                if !saw_exit {
                    cx.background_executor().timer(PTY_POLL_INTERVAL).await;
                    while batch.len() < PTY_MAX_BATCH_BYTES {
                        match rx.try_recv() {
                            Ok(PtyEvent::Output { data, .. }) => batch.extend_from_slice(&data),
                            Ok(PtyEvent::Exit { .. }) => {
                                saw_exit = true;
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                }
                let stop = cx.update(|cx| {
                    let Some(entity) = weak.upgrade() else {
                        return true;
                    };
                    entity.update(cx, |view, cx| {
                        if !batch.is_empty() {
                            view.feed_bytes(&batch, cx);
                        }
                        if saw_exit {
                            view.exited = true;
                            view.feed_bytes(b"\r\n[Process exited]\r\n", cx);
                        }
                    });
                    saw_exit
                });
                if stop {
                    break;
                }
            }
        }));
    }

    fn point_from_mouse(&self, pos: gpui_kit::Point<gpui_kit::Pixels>) -> TermPoint {
        let (v_row, col) = self.layout.get().hit_test(pos);
        let offset = self.term.lock().grid().display_offset() as i32;
        TermPoint::new(Line(v_row as i32 - offset), Column(col))
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let mode = *self.term.lock().mode();
        if let Some(bytes) = encode_key_event(event, mode) {
            self.write_input(&bytes);
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let mode = *self.term.lock().mode();
        if mode.contains(TermMode::SGR_MOUSE) {
            let (r, c) = self.layout.get().hit_test(event.position);
            if let Some(seq) = encode_mouse_sgr(event.button, true, c + 1, r + 1, event.modifiers) {
                self.write_input(&seq);
                return;
            }
        }
        if event.button == MouseButton::Left {
            let pt = self.point_from_mouse(event.position);
            let ty = if event.click_count >= 3 {
                SelectionType::Lines
            } else if event.click_count == 2 {
                SelectionType::Semantic
            } else {
                SelectionType::Simple
            };
            self.term.lock().selection = Some(Selection::new(ty, pt, Side::Left));
            self.selecting = true;
            cx.notify();
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting {
            return;
        }
        let pt = self.point_from_mouse(event.position);
        if let Some(sel) = self.term.lock().selection.as_mut() {
            sel.update(pt, Side::Right);
        }
        cx.notify();
    }

    fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        let mode = *self.term.lock().mode();
        if mode.contains(TermMode::SGR_MOUSE) {
            let (r, c) = self.layout.get().hit_test(event.position);
            if let Some(seq) = encode_mouse_sgr(event.button, false, c + 1, r + 1, event.modifiers)
            {
                self.write_input(&seq);
            }
        }
        self.selecting = false;
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lh = self.layout.get().line_height.max(1.0);
        let delta_y = event.delta.pixel_delta(px(lh)).y.as_f32();
        let lines = (delta_y / lh).round() as i32;
        if lines == 0 {
            return;
        }
        self.term.lock().scroll_display(Scroll::Delta(lines));
        cx.notify();
    }

    fn action_copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selection_or_visible_text(true);
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn action_paste(&mut self, _: &Paste, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
            self.write_input(&wrap_paste_bytes(&text, bracketed));
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let focused = self.focus.is_focused(window);
        let entity = cx.entity().clone();
        let on_resize: element::ResizeObserverFn = Rc::new(move |cols, rows, window, cx| {
            let e = entity.clone();
            window.defer(cx, move |_window, cx| {
                e.update(cx, |view, cx| {
                    view.resize_grid(cols, rows, cx);
                });
            });
        });

        div()
            .id(SharedId::new(&self.id))
            .track_focus(&self.focus)
            .size_full()
            .rounded(px(RADIUS_MD))
            .overflow_hidden()
            .bg(theme.term_bg)
            .border_1()
            .border_color(if focused {
                theme.accent_line
            } else {
                theme.term_line
            })
            .p_1()
            .on_action(cx.listener(Self::action_copy))
            .on_action(cx.listener(Self::action_paste))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::handle_mouse_up))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .child(TerminalCanvasElement::new(
                ElementId::Name(format!("term-canvas-{}", self.id).into()),
                self.term.clone(),
                theme,
                focused,
                self.layout.clone(),
                on_resize,
            ))
    }
}

struct SharedId;
impl SharedId {
    #[allow(clippy::new_ret_no_self)]
    fn new(id: &str) -> ElementId {
        ElementId::Name(format!("zhuye-terminal-{id}").into())
    }
}
