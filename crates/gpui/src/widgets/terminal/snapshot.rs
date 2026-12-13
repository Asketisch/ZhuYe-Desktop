//! 终端栅格短暂加锁快照提取器（脱离 `Term` 锁进行 GPU 文本整形与批量绘制）。

use std::sync::Arc;

use alacritty_terminal::grid::Indexed;
use alacritty_terminal::index::Point as TermPoint;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{RenderableContent, Term, TermMode};
use alacritty_terminal::vte::ansi::CursorShape;
use gpui_kit::{Font, Hsla, Pixels};
use parking_lot::Mutex;

use super::TerminalEventProxy;
use super::color::resolve_cell_colors;
use crate::theme::ZhuyeTheme;

#[derive(Debug, Clone)]
pub struct BgRectRun {
    pub(crate) row: usize,
    pub(crate) start_col: usize,
    pub(crate) col_span: usize,
    pub(crate) color: Hsla,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunStyleKey {
    pub(crate) fg: Hsla,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strikeout: bool,
}

#[derive(Debug, Clone)]
pub struct StyledChunk {
    pub(crate) start_col: usize,
    pub(crate) is_wide: bool,
    pub(crate) text: String,
    pub(crate) runs: Vec<(usize, RunStyleKey)>,
}

/// 终端绘制快照（公开给 `TerminalCanvasElement` 作为 `Element::PrepaintState`）。
pub struct TerminalPaintSnapshot {
    pub(crate) cell_width: Pixels,
    pub(crate) line_height: Pixels,
    pub(crate) font_size: Pixels,
    pub(crate) base_font: Font,
    pub(crate) bg_color: Hsla,
    pub(crate) cursor_color: Hsla,
    pub(crate) focused: bool,
    pub(crate) cursor: Option<(usize, usize, CursorShape)>,
    pub(crate) bg_runs: Vec<BgRectRun>,
    pub(crate) rows: Vec<(usize, Vec<StyledChunk>)>,
}

/// 短暂锁定终端栅格并提取一帧自足绘制快照。
pub(crate) fn extract_paint_snapshot(
    term_lock: &Arc<Mutex<Term<TerminalEventProxy>>>,
    theme: &ZhuyeTheme,
    base_font: Font,
    font_size: Pixels,
    cell_width: Pixels,
    line_height: Pixels,
    focused: bool,
) -> TerminalPaintSnapshot {
    let term = term_lock.lock();
    let content: RenderableContent<'_> = term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor_row_i32 = content.cursor.point.line.0 + offset;
    let cursor = if cursor_row_i32 >= 0
        && content.mode.contains(TermMode::SHOW_CURSOR)
        && content.cursor.shape != CursorShape::Hidden
    {
        Some((
            cursor_row_i32 as usize,
            content.cursor.point.column.0,
            content.cursor.shape,
        ))
    } else {
        None
    };

    let mut bg_runs: Vec<BgRectRun> = Vec::new();
    let mut rows: Vec<(usize, Vec<StyledChunk>)> = Vec::new();
    let mut active_bg: Option<BgRectRun> = None;
    let mut cur_row: Option<usize> = None;
    let mut chunk_next_col: usize = 0;

    for indexed in content.display_iter {
        let Indexed { point: pt, cell } = indexed;
        let v_row_i32 = pt.line.0 + offset;
        if v_row_i32 < 0 {
            continue;
        }
        let v_row = v_row_i32 as usize;
        let v_col = pt.column.0;
        let selected = content.selection.is_some_and(|sel| {
            sel.contains_cell(
                &indexed,
                TermPoint::new(pt.line, pt.column),
                content.cursor.shape,
            )
        });

        let (fg, bg) = resolve_cell_colors(
            cell.fg,
            cell.bg,
            cell.flags,
            content.colors,
            theme,
            selected,
        );

        if let Some(bg_color) = bg {
            if let Some(run) = active_bg.as_mut()
                && run.row == v_row
                && run.start_col + run.col_span == v_col
                && run.color == bg_color
            {
                run.col_span += 1;
            } else {
                if let Some(prev) = active_bg.take() {
                    bg_runs.push(prev);
                }
                active_bg = Some(BgRectRun {
                    row: v_row,
                    start_col: v_col,
                    col_span: 1,
                    color: bg_color,
                });
            }
        } else if let Some(prev) = active_bg.take() {
            bg_runs.push(prev);
        }

        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }

        if rows.last().is_none_or(|(r, _)| *r != v_row) {
            rows.push((v_row, Vec::new()));
            cur_row = Some(v_row);
            chunk_next_col = 0;
        }
        let (_, row_chunks) = rows.last_mut().expect("row just pushed");
        let ch = if cell.c == '\0' { ' ' } else { cell.c };
        let is_wide = cell.flags.contains(Flags::WIDE_CHAR)
            || unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1) > 1;
        let style_key = RunStyleKey {
            fg,
            bold: cell.flags.contains(Flags::BOLD),
            italic: cell.flags.contains(Flags::ITALIC),
            underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
            strikeout: cell.flags.contains(Flags::STRIKEOUT),
        };

        // 连续同宽字符（含连续 CJK 宽字形）合并成单段，绘制期通过 force_width (1x/2x cell_width) 严格对齐栅格。
        let need_new_chunk = match row_chunks.last() {
            None => true,
            Some(prev) => {
                prev.is_wide != is_wide || (cur_row == Some(v_row) && v_col != chunk_next_col)
            }
        };
        if need_new_chunk {
            row_chunks.push(StyledChunk {
                start_col: v_col,
                is_wide,
                text: String::new(),
                runs: Vec::new(),
            });
        }
        chunk_next_col = v_col + if is_wide { 2 } else { 1 };
        let chunk = row_chunks.last_mut().expect("chunk just pushed");
        let start_len = chunk.text.len();
        chunk.text.push(ch);
        if let Some(zw) = cell.zerowidth() {
            for z in zw {
                chunk.text.push(*z);
            }
        }
        let char_bytes = chunk.text.len() - start_len;
        if let Some((prev_len, prev_key)) = chunk.runs.last_mut()
            && *prev_key == style_key
        {
            *prev_len += char_bytes;
        } else {
            chunk.runs.push((char_bytes, style_key));
        }
    }
    if let Some(prev) = active_bg {
        bg_runs.push(prev);
    }

    TerminalPaintSnapshot {
        cell_width,
        line_height,
        font_size,
        base_font,
        bg_color: theme.term_bg,
        cursor_color: theme.fg,
        focused,
        cursor,
        bg_runs,
        rows,
    }
}
