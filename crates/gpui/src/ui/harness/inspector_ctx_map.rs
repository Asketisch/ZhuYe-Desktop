//! 检查器「上下文窗口」主可视化分发（3D 硅晶核心体块沙盘 / 400 格华夫矩阵）及交互状态容器。

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, Hsla, IntoElement as _, ParentElement as _, Pixels,
    Styled, div, prelude::FluentBuilder as _, px,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{CtxItem, CtxPartKind, CtxWindowData};
use super::inspector_ctx_die::SiliconDieView;
use super::inspector_ctx_layout::cells_of;
use super::inspector_ctx_waffle::{render_cell_tooltip, render_waffle_grid};
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::{tr, tr_vars};

/// 主图展示模式：3D 硅晶核心体块沙盘（默认）或 400 格方格矩阵。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CtxLook {
    #[default]
    Die,
    Grid,
}

/// 下方内容明细类目过滤。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CtxFilter {
    #[default]
    All,
    Part(CtxPartKind),
}

/// 跨图例 / 网格 / 条目行的高亮与悬浮提示目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtxHover {
    Cell(usize),
    Part(CtxPartKind),
    Free,
    Row(CtxPartKind, String),
}

/// 检查器上下文窗口卡片的交互状态（挂载在 `InspectorView` 内）。
#[derive(Debug, Clone)]
pub struct InspectorCtxUiState {
    pub folded: bool,
    pub look: CtxLook,
    pub filter: CtxFilter,
    pub show_all: bool,
    pub hover: Option<CtxHover>,
    pub spark_hover_idx: Option<usize>,
    pub viz_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub waffle_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub spark_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for InspectorCtxUiState {
    fn default() -> Self {
        Self {
            folded: false,
            look: CtxLook::Die,
            filter: CtxFilter::All,
            show_all: false,
            hover: None,
            spark_hover_idx: None,
            viz_bounds: Rc::new(Cell::new(None)),
            waffle_bounds: Rc::new(Cell::new(None)),
            spark_bounds: Rc::new(Cell::new(None)),
        }
    }
}

pub(crate) fn part_color(kind: CtxPartKind, pal: &CtxPalette) -> Hsla {
    match kind {
        CtxPartKind::System => pal.system,
        CtxPartKind::Tools => pal.tools,
        CtxPartKind::Skills => pal.skills,
        CtxPartKind::Memory => pal.memory,
        CtxPartKind::Files => pal.files,
        CtxPartKind::Results => pal.results,
        CtxPartKind::Chat => pal.chat,
    }
}

pub(crate) fn localized_item_name(item: &CtxItem, cx: &App) -> String {
    match item.tag {
        "turn" => tr_vars("contextWindow.item.turn", &[("n", item.name.as_str())], cx),
        "turns" => tr_vars(
            "contextWindow.item.earlierTurns",
            &[("n", item.count.to_string())],
            cx,
        ),
        "more" => tr_vars(
            "contextWindow.item.more",
            &[("n", item.count.to_string())],
            cx,
        ),
        _ => match item.name.as_str() {
            "prompt" => tr("contextWindow.item.prompt", cx),
            "environment" => tr("contextWindow.item.environment", cx),
            "reminders" => tr("contextWindow.item.reminders", cx),
            "skills" => tr("contextWindow.item.skills", cx),
            "compacted" => tr("contextWindow.item.compacted", cx),
            _ => item.name.clone(),
        },
    }
}

/// 折叠状态下头部内联微型分段占比条（对齐 `.ctx-stack`）。
pub(crate) fn render_folded_stack_bar(
    data: &CtxWindowData,
    pal: &CtxPalette,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    let scale = data.window_tokens.max(data.used_tokens).max(1) as f32;
    div()
        .flex_1()
        .min_w(px(28.0))
        .max_w(px(160.0))
        .h(px(6.0))
        .rounded(px(99.0))
        .bg(t.fill)
        .overflow_hidden()
        .flex()
        .children(data.parts.iter().filter(|p| p.tokens > 0).map(|p| {
            let w_ratio = (p.tokens as f32 / scale).clamp(0.0, 1.0);
            div()
                .h_full()
                .w(gpui_kit::relative(w_ratio))
                .bg(part_color(p.kind, pal))
        }))
}

/// 渲染主可视化区（默认 3D 硅晶核心体块沙盘，或 400 格华夫矩阵）及其悬浮提示框。
pub(crate) fn render_context_viz(
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    die_view: &Entity<SiliconDieView>,
    viz_width: f32,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> AnyElement {
    if ui.look == CtxLook::Die {
        return die_view.clone().into_any_element();
    }

    let cells = cells_of(data);
    let bounds_cell = ui.viz_bounds.clone();
    let tip = match &ui.hover {
        Some(CtxHover::Cell(idx)) => cells
            .get(*idx)
            .map(|c| render_cell_tooltip(c.as_ref(), data, pal, cx)),
        _ => None,
    };

    div()
        .relative()
        .w_full()
        .child(render_waffle_grid(&cells, data, ui, viz_width, t, pal, cx))
        .child(
            gpui_kit::canvas(
                move |b, _, _| {
                    bounds_cell.set(Some(b));
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .when_some(tip, |this, tip_el| {
            this.child(
                div()
                    .absolute()
                    .bottom(px(8.0))
                    .left(px(8.0))
                    .max_w(px(268.0))
                    .child(tip_el),
            )
        })
        .into_any_element()
}
