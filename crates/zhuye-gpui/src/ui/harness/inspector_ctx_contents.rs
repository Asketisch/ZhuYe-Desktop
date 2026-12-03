//! 检查器「上下文窗口」内容分类筛选列表与卡片底部路径/轮次摘要。

use gpui_kit::{
    App, Context, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, prelude::FluentBuilder as _, px,
};

use super::inspector::InspectorView;
use super::inspector_ctx_data::{CtxItem, CtxPartKind, CtxWindowData, fmt_k, split_file_display};
use super::inspector_ctx_map::{
    CtxFilter, CtxHover, InspectorCtxUiState, localized_item_name, part_color,
};
use crate::theme::ctx_palette::CtxPalette;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};

const DEFAULT_ROWS_SHOWN: usize = 8;

/// 渲染「内容」区域（分类筛选标签 + 降序明细行 + 显示全部折叠切换）。
pub(super) fn render_contents_section(
    data: &CtxWindowData,
    ui: &InspectorCtxUiState,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    let active_filter = match ui.filter {
        CtxFilter::Part(k) if !data.parts.iter().any(|p| p.kind == k && p.tokens > 0) => {
            CtxFilter::All
        }
        other => other,
    };

    let mut rows: Vec<(CtxPartKind, &CtxItem)> = match active_filter {
        CtxFilter::All => data
            .parts
            .iter()
            .flat_map(|p| p.items.iter().map(move |it| (p.kind, it)))
            .collect(),
        CtxFilter::Part(kind) => data
            .parts
            .iter()
            .filter(|p| p.kind == kind)
            .flat_map(|p| p.items.iter().map(move |it| (p.kind, it)))
            .collect(),
    };
    rows.sort_by_key(|item| std::cmp::Reverse(item.1.tokens));
    let total_rows = rows.len();
    let most = rows.iter().map(|r| r.1.tokens).max().unwrap_or(1).max(1);
    let shown_count = if ui.show_all {
        total_rows
    } else {
        total_rows.min(DEFAULT_ROWS_SHOWN)
    };

    div()
        .w_full()
        .pt(px(10.0))
        .border_t_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg_3)
                        .child(tr("contextWindow.contents", cx)),
                )
                .child(render_filter_pills(data, active_filter, t, cx)),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .children(
                    rows.into_iter()
                        .take(shown_count)
                        .enumerate()
                        .map(|(i, (kind, it))| render_content_row(i, kind, it, most, t, pal, cx)),
                )
                .when(total_rows == 0, |col| {
                    col.child(
                        div()
                            .py(px(4.0))
                            .text_size(px(12.0))
                            .text_color(t.fg_4)
                            .child(tr("contextWindow.nothingInIt", cx)),
                    )
                }),
        )
        .when(total_rows > DEFAULT_ROWS_SHOWN, |col| {
            let label = if ui.show_all {
                tr("contextWindow.showFewer", cx)
            } else {
                tr_vars(
                    "contextWindow.showAll",
                    &[("n", total_rows.to_string())],
                    cx,
                )
            };
            col.child(
                div()
                    .id("ctx-more-btn")
                    .debug_selector(|| "ctx-more-btn".into())
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(t.fg_3)
                    .hover(|s| s.text_color(t.fg))
                    .child(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ctx_ui.show_all = !this.ctx_ui.show_all;
                        cx.notify();
                    })),
            )
        })
}

fn render_filter_pills(
    data: &CtxWindowData,
    active: CtxFilter,
    t: &ZhuyeTheme,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(7.0))
        .bg(t.fill)
        .child(
            filter_tab_btn(
                "ctx-tab-all",
                tr("common.all", cx),
                active == CtxFilter::All,
                t,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ctx_ui.filter = CtxFilter::All;
                this.ctx_ui.show_all = false;
                this.sync_die_interaction(cx);
                cx.notify();
            })),
        )
        .children(data.parts.iter().filter(|p| p.tokens > 0).map(|p| {
            let kind = p.kind;
            let on = active == CtxFilter::Part(kind);
            filter_tab_btn(("ctx-tab", kind as usize), tr(kind.label_i18n(), cx), on, t).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.ctx_ui.filter = CtxFilter::Part(kind);
                    this.ctx_ui.show_all = false;
                    this.sync_die_interaction(cx);
                    cx.notify();
                }),
            )
        }))
}

fn filter_tab_btn(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(20.0))
        .px(px(8.0))
        .rounded(px(RADIUS_XS))
        .cursor_pointer()
        .flex()
        .items_center()
        .text_size(px(11.0))
        .font_weight(if active {
            gpui_kit::FontWeight::MEDIUM
        } else {
            gpui_kit::FontWeight::NORMAL
        })
        .text_color(if active { t.fg } else { t.fg_3 })
        .when(active, |b| {
            b.bg(t.surface_2).border_1().border_color(t.line)
        })
        .child(label)
}

fn render_content_row(
    idx: usize,
    kind: CtxPartKind,
    item: &CtxItem,
    most: u32,
    t: &ZhuyeTheme,
    pal: &CtxPalette,
    cx: &mut Context<InspectorView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let col = part_color(kind, pal);
    let hover_bg = t.fill;
    let name_str = localized_item_name(item, cx);
    let (primary, dir_opt) = split_file_display(kind, &name_str);
    let bar_ratio = (item.tokens as f32 / most as f32).clamp(0.02, 1.0);
    let row_name_key = item.name.clone();

    div()
        .id(("ctx-row", idx))
        .w_full()
        .min_h(px(26.0))
        .px(px(6.0))
        .rounded(px(RADIUS_SM))
        .flex()
        .items_center()
        .gap(px(8.0))
        .hover(move |s| s.bg(hover_bg))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.ctx_ui.hover = Some(CtxHover::Row(kind, row_name_key.clone()));
            } else if matches!(
                &this.ctx_ui.hover,
                Some(CtxHover::Row(k, n)) if *k == kind && *n == row_name_key
            ) {
                this.ctx_ui.hover = None;
            }
            this.sync_die_interaction(cx);
            cx.notify();
        }))
        .child(
            div()
                .w(px(8.0))
                .h(px(8.0))
                .rounded(px(2.5))
                .flex_shrink_0()
                .bg(col),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_baseline()
                .gap(px(6.0))
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(primary),
                )
                .when_some(dir_opt, |row, dir| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(11.0))
                            .text_color(t.fg_4)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(dir),
                    )
                }),
        )
        .when(
            item.count > 1 && !matches!(item.tag, "turns" | "more"),
            |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(t.fg_3)
                        .child(format!("×{}", item.count)),
                )
            },
        )
        .when(
            !matches!(item.tag, "" | "turn" | "turns" | "more" | "compacted"),
            |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(RADIUS_XS))
                        .bg(t.fill)
                        .text_size(px(10.0))
                        .text_color(t.fg_3)
                        .child(item.tag),
                )
            },
        )
        .child(
            div()
                .w(px(56.0))
                .h(px(4.0))
                .flex_shrink_0()
                .rounded(px(2.0))
                .bg(t.fill)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded(px(2.0))
                        .w(gpui_kit::relative(bar_ratio))
                        .bg(col),
                ),
        )
        .child(
            div()
                .w(px(42.0))
                .flex_shrink_0()
                .text_right()
                .text_size(px(11.5))
                .text_color(t.fg_2)
                .child(fmt_k(u64::from(item.tokens))),
        )
}

/// 渲染底部会话面包屑路径与总轮数统计。
pub(super) fn render_card_footer(data: &CtxWindowData, t: &ZhuyeTheme, cx: &App) -> gpui_kit::Div {
    let turns_label = if data.turns_count == 1 {
        tr("contextWindow.turnOne", cx)
    } else {
        tr_vars(
            "contextWindow.turnsMany",
            &[("n", data.turns_count.to_string())],
            cx,
        )
    };
    let mut notes = Vec::new();
    if data.compacted_note {
        notes.push(tr("contextWindow.compactedNote", cx));
    }
    if data.turns_count > 0 {
        notes.push(turns_label);
    }

    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .text_size(px(11.0))
        .text_color(t.fg_3)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(data.session_crumbs.clone()),
        )
        .when(!notes.is_empty(), |row| {
            row.child(div().flex_shrink_0().child(notes.join(" · ")))
        })
}
