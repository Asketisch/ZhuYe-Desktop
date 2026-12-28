//! 自定义 GPU 终端绘制元素（直接驱动 `Window::paint_quad` 与 `shape_line`）。
//!
//! 网格数据抽取见 [`super::snapshot`]；本模块负责计算字符细胞度量、自适应汇报
//! `cols × rows` 尺寸变更并执行 GPU 矢量背景、窄/宽字符分层整形及多形态光标绘制。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi::CursorShape;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Bounds, Corners, Edges, Element, ElementId, Font, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, PaintQuad, Pixels, Point, SharedString, StrikethroughStyle,
    Style, TextAlign, TextRun, UnderlineStyle, Window, fill, font, point, px, size,
};
use parking_lot::Mutex;

use super::TerminalEventProxy;
use super::snapshot::{RunStyleKey, TerminalPaintSnapshot, extract_paint_snapshot};
use crate::theme::ZhuyeTheme;

/// 从鼠标物理坐标计算终端栅格快照（用于选区与鼠标上报命中）。
#[derive(Debug, Clone, Copy)]
pub struct TerminalLayoutSnapshot {
    pub origin_x: f32,
    pub origin_y: f32,
    pub cell_width: f32,
    pub line_height: f32,
    pub cols: usize,
    pub rows: usize,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

impl Default for TerminalLayoutSnapshot {
    fn default() -> Self {
        Self {
            origin_x: 0.0,
            origin_y: 0.0,
            cell_width: 8.0,
            line_height: 18.0,
            cols: 80,
            rows: 24,
            cursor_row: 0,
            cursor_col: 0,
        }
    }
}

impl TerminalLayoutSnapshot {
    /// 将窗口点坐标换算为视口内的 `(row, col)`（从 0 起算，已钳制到终端边界）。
    pub fn hit_test(&self, pos: Point<Pixels>) -> (usize, usize) {
        let cw = self.cell_width.max(1.0);
        let lh = self.line_height.max(1.0);
        let col = (((pos.x.as_f32() - self.origin_x) / cw).floor() as isize)
            .clamp(0, self.cols.saturating_sub(1) as isize) as usize;
        let row = (((pos.y.as_f32() - self.origin_y) / lh).floor() as isize)
            .clamp(0, self.rows.saturating_sub(1) as isize) as usize;
        (row, col)
    }
}

/// 终端自适应重排回调（当容器尺寸变化导致行列数改变时触发）。
pub type ResizeObserverFn = Rc<dyn Fn(usize, usize, &mut Window, &mut App)>;

/// 自绘 `gpui::Element` 终端栅格画布。
pub struct TerminalCanvasElement {
    id: ElementId,
    term: Arc<Mutex<Term<TerminalEventProxy>>>,
    theme: ZhuyeTheme,
    focused: bool,
    snapshot_cell: Rc<Cell<TerminalLayoutSnapshot>>,
    on_resize: ResizeObserverFn,
}

impl TerminalCanvasElement {
    pub fn new(
        id: ElementId,
        term: Arc<Mutex<Term<TerminalEventProxy>>>,
        theme: ZhuyeTheme,
        focused: bool,
        snapshot_cell: Rc<Cell<TerminalLayoutSnapshot>>,
        on_resize: ResizeObserverFn,
    ) -> Self {
        Self {
            id,
            term,
            theme,
            focused,
            snapshot_cell,
            on_resize,
        }
    }
}

impl Element for TerminalCanvasElement {
    type RequestLayoutState = Style;
    type PrepaintState = TerminalPaintSnapshot;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui_kit::relative(1.0).into();
        style.size.height = gpui_kit::relative(1.0).into();
        let layout_id = window.request_layout(style.clone(), [], cx);
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _style: &mut Style,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let mono_family = cx.theme().mono_font_family.clone();
        let base_font = font(mono_family);
        let font_size = px(self.theme.fs_sm.max(11.0));
        let font_id = window.text_system().resolve_font(&base_font);
        let cell_width = window
            .text_system()
            .layout_width(font_id, font_size, 'M')
            .max(px(6.0));
        let line_height = px((font_size.as_f32() * 1.45).round().max(14.0));

        let cols = ((bounds.size.width.as_f32() / cell_width.as_f32()).floor() as usize).max(2);
        let rows = ((bounds.size.height.as_f32() / line_height.as_f32()).floor() as usize).max(1);

        let prev = self.snapshot_cell.get();
        self.snapshot_cell.set(TerminalLayoutSnapshot {
            origin_x: bounds.origin.x.as_f32(),
            origin_y: bounds.origin.y.as_f32(),
            cell_width: cell_width.as_f32(),
            line_height: line_height.as_f32(),
            cols,
            rows,
            cursor_row: prev.cursor_row,
            cursor_col: prev.cursor_col,
        });
        if prev.cols != cols || prev.rows != rows {
            (self.on_resize)(cols, rows, window, cx);
        }

        let snap = extract_paint_snapshot(
            &self.term,
            &self.theme,
            base_font,
            font_size,
            cell_width,
            line_height,
            self.focused,
        );
        let (cursor_row, cursor_col) = snap.cursor.map_or((0, 0), |(r, c, _)| (r, c));
        self.snapshot_cell.set(TerminalLayoutSnapshot {
            origin_x: bounds.origin.x.as_f32(),
            origin_y: bounds.origin.y.as_f32(),
            cell_width: cell_width.as_f32(),
            line_height: line_height.as_f32(),
            cols,
            rows,
            cursor_row,
            cursor_col,
        });
        snap
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _style: &mut Style,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cw = prepaint.cell_width.as_f32();
        let lh = prepaint.line_height.as_f32();
        let fs = prepaint.font_size.as_f32();

        // 1) 铺设终端底色。
        window.paint_quad(fill(bounds, prepaint.bg_color));

        // 2) 批量绘制合并后的单元格与选区背景矩形。
        for bg in &prepaint.bg_runs {
            let quad_bounds = Bounds::new(
                point(
                    bounds.origin.x + px(bg.start_col as f32 * cw),
                    bounds.origin.y + px(bg.row as f32 * lh),
                ),
                size(px(bg.col_span as f32 * cw), prepaint.line_height),
            );
            window.paint_quad(fill(quad_bounds, bg.color));
        }

        // 3) 逐行分段绘制窄/宽字形块（窄字符严格等宽对齐，宽 CJK 字符按列起点 2x 展宽不挤压）。
        let line_spacing_pad = px(((lh - fs) * 0.2).max(0.0));
        for (row_idx, chunks) in &prepaint.rows {
            let y = bounds.origin.y + px(*row_idx as f32 * lh) + line_spacing_pad;
            for chunk in chunks {
                if chunk.text.is_empty() || chunk.runs.is_empty() {
                    continue;
                }
                let text_runs: Vec<TextRun> = chunk
                    .runs
                    .iter()
                    .map(|(len, key)| build_text_run(*len, key, &prepaint.base_font))
                    .collect();
                let force_w = Some(if chunk.is_wide {
                    prepaint.cell_width * 2.0
                } else {
                    prepaint.cell_width
                });
                let shaped = window.text_system().shape_line(
                    SharedString::from(chunk.text.clone()),
                    prepaint.font_size,
                    &text_runs,
                    force_w,
                );
                let origin = point(bounds.origin.x + px(chunk.start_col as f32 * cw), y);
                let _ = shaped.paint(
                    origin,
                    prepaint.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }

        // 4) 绘制硬件/软件光标（块、下划线、竖线、空心框）。
        if let Some((row, col, shape)) = prepaint.cursor {
            paint_cursor(
                bounds,
                row,
                col,
                prepaint.cell_width,
                prepaint.line_height,
                shape,
                prepaint.cursor_color,
                prepaint.focused,
                window,
            );
        }
    }
}

fn build_text_run(len: usize, key: &RunStyleKey, base_font: &Font) -> TextRun {
    let mut f = base_font.clone();
    if key.bold {
        f = f.bold();
    }
    if key.italic {
        f = f.italic();
    }
    TextRun {
        len,
        font: f,
        color: key.fg,
        background_color: None,
        underline: key.underline.then(|| UnderlineStyle {
            thickness: px(1.0),
            color: Some(key.fg),
            wavy: false,
        }),
        strikethrough: key.strikeout.then(|| StrikethroughStyle {
            thickness: px(1.0),
            color: Some(key.fg),
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_cursor(
    bounds: Bounds<Pixels>,
    row: usize,
    col: usize,
    cell_w: Pixels,
    line_h: Pixels,
    shape: CursorShape,
    color: Hsla,
    focused: bool,
    window: &mut Window,
) {
    if shape == CursorShape::Hidden {
        return;
    }
    let x = bounds.origin.x + px(col as f32 * cell_w.as_f32());
    let y = bounds.origin.y + px(row as f32 * line_h.as_f32());

    let effective = if !focused && shape == CursorShape::Block {
        CursorShape::HollowBlock
    } else {
        shape
    };

    match effective {
        CursorShape::Block => {
            let mut c = color;
            c.a *= 0.45;
            window.paint_quad(fill(Bounds::new(point(x, y), size(cell_w, line_h)), c));
        }
        CursorShape::Underline => {
            let h = px(2.0);
            window.paint_quad(fill(
                Bounds::new(point(x, y + line_h - h), size(cell_w, h)),
                color,
            ));
        }
        CursorShape::Beam => {
            window.paint_quad(fill(Bounds::new(point(x, y), size(px(2.0), line_h)), color));
        }
        CursorShape::HollowBlock => {
            window.paint_quad(PaintQuad {
                bounds: Bounds::new(point(x, y), size(cell_w, line_h)),
                corner_radii: Corners::default(),
                background: Hsla::transparent_black().into(),
                border_widths: Edges::all(px(1.0)),
                border_color: color,
                border_style: gpui_kit::BorderStyle::Solid,
            });
        }
        CursorShape::Hidden => {}
    }
}
