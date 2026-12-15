//! 「能力 / 调用成本」折线图卡片组件（比例滑块、交互画布容器、最优模型胶囊与口径说明）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::{
    Bounds, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled, canvas,
    div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::leaderboards::{ChartAxisBounds, CostCapabilityPoint};

use super::LeaderboardsView;
use super::leaderboards_chart_paint::{
    ProjectedCostDot, find_nearest_dot, fmt_cost, paint_cost_chart,
};
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::provider_icons::render_leaderboard_provider_icon;

/// 渲染「能力 / 调用成本」折线图卡片。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_cost_chart_card(
    points: &[CostCapabilityPoint],
    bounds_data: ChartAxisBounds,
    input_share_pct: f32,
    ratio_slider: &Entity<SliderState>,
    hovered_id: Option<&str>,
    selected_id: Option<&str>,
    chart_bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>>,
    projected_dots: Rc<RefCell<Vec<ProjectedCostDot>>>,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let in_pct = input_share_pct.round().clamp(0.0, 100.0) as u32;
    let out_pct = 100 - in_pct;
    let frontier_models: Vec<CostCapabilityPoint> =
        points.iter().filter(|p| p.is_frontier).cloned().collect();
    let active_id = hovered_id.or(selected_id).map(str::to_string);

    let pts_paint = points.to_vec();
    let dots_write = projected_dots.clone();
    let dots_move = projected_dots.clone();
    let dots_click = projected_dots;
    let bounds_write = chart_bounds_cell;
    let theme_paint = *t;

    div()
        .id("lb-cost-chart-card")
        .debug_selector(|| "lb-cost-chart-card".into())
        .w_full()
        .rounded(px(RADIUS_LG))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(tr("leaderboards.chartTitle", cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(div().w(px(10.0)).h(px(2.0)).bg(t.accent))
                        .child(tr("leaderboards.frontier", cx)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.line)
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("leaderboards.inputShare", cx)),
                )
                .child(
                    div()
                        .id("lb-ratio-slider-wrap")
                        .flex_1()
                        .min_w(px(72.0))
                        .child(Slider::new(ratio_slider).horizontal()),
                )
                .child(
                    div()
                        .id("lb-ratio-readout")
                        .debug_selector(|| "lb-ratio-readout".into())
                        .flex_shrink_0()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(t.fg_2)
                        .child(format!("{in_pct}% / {out_pct}%")),
                ),
        )
        .child(if points.is_empty() {
            div()
                .h(px(120.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_4)
                .child(tr("leaderboards.noPrice", cx))
                .into_any_element()
        } else {
            div()
                .id("lb-cost-chart")
                .debug_selector(|| "lb-cost-chart".into())
                .w_full()
                .h(px(276.0))
                .rounded(px(RADIUS_SM))
                .bg(t.bg)
                .border_1()
                .border_color(t.line)
                .overflow_hidden()
                .child(
                    canvas(
                        move |b, _, _| {
                            bounds_write.set(Some(b));
                        },
                        move |b, (), window, cx| {
                            let mut dots_ref = dots_write.borrow_mut();
                            paint_cost_chart(
                                b,
                                &pts_paint,
                                bounds_data,
                                active_id.as_deref(),
                                &theme_paint,
                                &mut dots_ref,
                                window,
                                cx,
                            );
                        },
                    )
                    .size_full(),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let hit = find_nearest_dot(&dots_move.borrow(), ev.position, 14.0);
                    if this.hovered_model_id() != hit.as_deref() {
                        this.set_hovered_model(hit, cx);
                    }
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered && this.hovered_model_id().is_some() {
                        this.set_hovered_model(None, cx);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        if let Some(id) = find_nearest_dot(&dots_click.borrow(), ev.position, 16.0)
                        {
                            this.select_model_from_chart(id, cx);
                        }
                    }),
                )
                .into_any_element()
        })
        .when(!frontier_models.is_empty(), |card| {
            let hover_fill = t.fill;
            card.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .children(frontier_models.into_iter().map(|fm| {
                        let cid = fm.canonical_id.clone();
                        let cid_sel = cid.clone();
                        let is_sel = selected_id == Some(cid.as_str());
                        div()
                            .id(gpui_kit::SharedString::from(format!(
                                "lb-frontier-chip-{cid}"
                            )))
                            .debug_selector(move || format!("lb-frontier-chip-{cid_sel}"))
                            .px(px(6.0))
                            .py(px(2.5))
                            .rounded(px(RADIUS_SM))
                            .bg(if is_sel { t.accent_soft } else { t.surface_2 })
                            .border_1()
                            .border_color(if is_sel { t.accent_line } else { t.line })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_fill))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(t.fs_xs))
                            .text_color(if is_sel { t.accent } else { t.fg_2 })
                            .child(render_leaderboard_provider_icon(
                                &fm.provider,
                                &fm.display_name,
                                14.0,
                                t,
                            ))
                            .child(format!(
                                "{} · {:.1} · ${}",
                                fm.display_name,
                                fm.composite_score,
                                fmt_cost(fm.cost_usd_1m)
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_model_from_chart(cid.clone(), cx);
                            }))
                    })),
            )
        })
        .child(
            div()
                .text_size(px(t.fs_xs - 0.5))
                .text_color(t.fg_4)
                .child(tr_vars(
                    "leaderboards.chartNote",
                    &[("count", points.len().to_string())],
                    cx,
                )),
        )
}
