//! 集成终端对中文/CJK 系统输入法（IME Preedit / 候选框光标跟随 / 上屏）的支持。

use std::ops::Range;

use gpui_kit::{
    Bounds, Context, EntityInputHandler, Pixels, UTF16Selection, Window, point, px, size,
};

use super::TerminalView;

/// 终端输入法预编辑状态。
#[derive(Debug, Default)]
pub(super) struct TerminalImeState {
    pub(super) marked_text: String,
    pub(super) selected_utf16: Range<usize>,
}

impl TerminalImeState {
    pub(super) fn marked_range_utf16(&self) -> Option<Range<usize>> {
        if self.marked_text.is_empty() {
            None
        } else {
            Some(0..self.marked_text.encode_utf16().count())
        }
    }

    pub(super) fn set_marked(&mut self, text: &str, new_selected_range: Option<Range<usize>>) {
        self.marked_text = text.to_string();
        let len = self.marked_text.encode_utf16().count();
        self.selected_utf16 = match new_selected_range {
            Some(r) => r.start.min(len)..r.end.min(len),
            None => len..len,
        };
    }

    pub(super) fn clear(&mut self) {
        self.marked_text.clear();
        self.selected_utf16 = 0..0;
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let utf16: Vec<u16> = self.ime.marked_text.encode_utf16().collect();
        if range_utf16.start > range_utf16.end || range_utf16.end > utf16.len() {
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

    fn unmark_text(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        if !self.ime.marked_text.is_empty() {
            self.ime.clear();
            window.notify_text_input_changed(&self.focus);
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.ime.clear();
        if !new_text.is_empty() {
            // 修复原因/依据：IME 确认上屏的 UTF-8 字符串直接写入 PTY，避免经 KeyDownEvent 逐字符丢弃非 ASCII。
            self.write_input(new_text.as_bytes());
        }
        window.notify_text_input_changed(&self.focus);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.ime.set_marked(new_text, new_selected_range);
        window.notify_text_input_changed(&self.focus);
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let snap = self.layout.get();
        let x = snap.origin_x + snap.cursor_col as f32 * snap.cell_width.max(1.0);
        let y = snap.origin_y + snap.cursor_row as f32 * snap.line_height.max(1.0);
        Some(Bounds::new(
            point(px(x), px(y)),
            size(px(snap.cell_width.max(2.0)), px(snap.line_height.max(14.0))),
        ))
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
