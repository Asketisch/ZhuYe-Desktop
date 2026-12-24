//! 用量统计页的可视化图表组件：每日会话活跃趋势面积折线图与模型 Token 占比环形饼图。
//!
//! 所有图表色彩均从 `ZhuyeTheme` 语义令牌转换而来，禁止任何硬编码十六进制颜色。

use gpui_kit::component::chart::{AreaChart, PieChart};
use gpui_kit::{
    App, Hsla, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::telemetry::{DailyActivityBucket, ModelUsage};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{format_compact_tokens, pill_btn, tr};

/// 趋势折线/面积图单日数据点。
#[derive(Clone)]
struct DailyTrendPoint {
    label: SharedString,
    full_date: String,
    sessions: f64,
}

/// 模型分布饼图单个扇区数据。
#[derive(Clone)]
struct ModelShareSlice {
    name: SharedString,
    tokens: u64,
    value: f32,
    calls: u64,
    share_pct: f32,
    color: Hsla,
}

fn shift_hue(base: Hsla, offset: f32, lightness_delta: f32) -> Hsla {
    Hsla {
        h: (base.h + offset).rem_euclid(1.0),
        s: base.s.clamp(0.35, 0.85),
        l: (base.l + lightness_delta).clamp(0.30, 0.72),
        a: base.a,
    }
}

fn theme_palette(t: &ZhuyeTheme) -> [Hsla; 6] {
    [
        t.accent,
        t.ok,
        t.warn,
        shift_hue(t.accent, 0.48, 0.04),
        t.danger,
        shift_hue(t.accent, 0.72, -0.02),
    ]
}

fn build_model_slices(models: &[ModelUsage], t: &ZhuyeTheme, cx: &App) -> Vec<ModelShareSlice> {
    let total_tokens: u64 = models.iter().map(|m| m.total_tokens).sum();
    if total_tokens == 0 {
        return Vec::new();
    }
    let palette = theme_palette(t);
    let mut slices = Vec::new();
    let mut other_tokens: u64 = 0;
    let mut other_calls: u64 = 0;

    for (idx, m) in models.iter().enumerate() {
        if m.total_tokens == 0 {
            continue;
        }
        if idx < 5 {
            let pct = (m.total_tokens as f32 / total_tokens as f32) * 100.0;
            slices.push(ModelShareSlice {
                name: SharedString::from(m.model.clone()),
                tokens: m.total_tokens,
                value: m.total_tokens as f32,
                calls: m.calls,
                share_pct: pct,
                color: palette[idx % palette.len()],
            });
        } else {
            other_tokens = other_tokens.saturating_add(m.total_tokens);
            other_calls = other_calls.saturating_add(m.calls);
        }
    }
    if other_tokens > 0 {
        let pct = (other_tokens as f32 / total_tokens as f32) * 100.0;
        slices.push(ModelShareSlice {
            name: SharedString::from(tr("usage.chart.other", cx)),
            tokens: other_tokens,
            value: other_tokens as f32,
            calls: other_calls,
            share_pct: pct,
            color: t.fg_3,
        });
    }
    slices
}

/// 渲染顶部全局 KPI 摘要指标卡。
pub(super) fn render_global_kpis(
    models: &[ModelUsage],
    daily: &[DailyActivityBucket],
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Div {
    let total_tokens: u64 = models.iter().map(|m| m.total_tokens).sum();
    let total_calls: u64 = models.iter().map(|m| m.calls).sum();
    let priced_costs: Vec<f64> = models.iter().filter_map(|m| m.cost_usd).collect();
    let total_cost_opt = (!priced_costs.is_empty()).then(|| priced_costs.into_iter().sum::<f64>());
    let active_days = daily.iter().filter(|d| d.count > 0).count();

    div()
        .grid()
        .grid_cols(4)
        .gap(px(8.0))
        .child(kpi_card(
            &tr("usage.chart.totalTokens", cx),
            format_compact_tokens(total_tokens),
            t.accent,
            t,
        ))
        .child(kpi_card(
            &tr("usage.chart.totalCalls", cx),
            total_calls.to_string(),
            t.ok,
            t,
        ))
        .child(kpi_card(
            &tr("usage.cost", cx),
            match total_cost_opt {
                Some(total_cost) => format!("${total_cost:.4}"),
                None => "—".into(),
            },
            t.warn,
            t,
        ))
        .child(kpi_card(
            &tr("usage.chart.activeDays", cx),
            format!("{active_days}/{}", daily.len()),
            t.fg,
            t,
        ))
}

fn kpi_card(label: &str, value: String, accent_color: Hsla, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(px(t.fs_lg))
                .font_weight(gpui_kit::FontWeight::BOLD)
                .text_color(accent_color)
                .child(value),
        )
}

/// 渲染双栏图表主区：左侧每日会话趋势面积折线图 + 右侧模型用量环形饼图。
pub(super) fn render_charts_row<FRange>(
    daily: &[DailyActivityBucket],
    models: &[ModelUsage],
    trend_days: usize,
    t: &ZhuyeTheme,
    cx: &App,
    on_range: FRange,
) -> gpui_kit::Div
where
    FRange: Fn(usize, &mut gpui_kit::Window, &mut App) + Clone + 'static,
{
    let take_n = trend_days.min(daily.len());
    let start_idx = daily.len().saturating_sub(take_n);
    let points: Vec<DailyTrendPoint> = daily[start_idx..]
        .iter()
        .map(|b| {
            let short = b.date.get(5..).unwrap_or(&b.date).to_string();
            DailyTrendPoint {
                label: SharedString::from(short),
                full_date: b.date.clone(),
                sessions: b.count as f64,
            }
        })
        .collect();
    let y_max = points
        .iter()
        .map(|p| p.sessions)
        .fold(0.0_f64, f64::max)
        .max(4.0);
    let points_empty = points.is_empty();
    let has_trend_data = points.iter().any(|p| p.sessions > 0.0);

    let cb_30 = on_range.clone();
    let cb_91 = on_range;
    let trend_card = div()
        .flex_1()
        .min_w(px(0.0))
        .p(px(14.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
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
                        .child(tr("usage.chart.trendTitle", cx)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            pill_btn(
                                "usage-range-30",
                                tr("usage.chart.range30", cx),
                                trend_days <= 30,
                                t,
                            )
                            .on_click(move |_, w, cx| cb_30(30, w, cx)),
                        )
                        .child(
                            pill_btn(
                                "usage-range-91",
                                tr("usage.chart.range91", cx),
                                trend_days > 30,
                                t,
                            )
                            .on_click(move |_, w, cx| cb_91(91, w, cx)),
                        ),
                ),
        )
        .child(
            div()
                .h(px(210.0))
                .w_full()
                .when(!points_empty, |box_el| {
                    let tick_step = if take_n <= 30 { 5 } else { 15 };
                    let series_name = tr("usage.chart.sessions", cx);
                    box_el.child(
                        AreaChart::new(points)
                            .id("usage-daily-trend-chart")
                            .x(|p| p.label.clone())
                            .y(|p| p.sessions)
                            .stroke(t.accent)
                            .fill(t.accent.opacity(0.20))
                            .natural()
                            .tick_margin(tick_step)
                            .y_axis(true)
                            .grid(true)
                            .y_domain(0.0, y_max)
                            .name(series_name)
                            .tooltip_title(|p| SharedString::from(p.full_date.clone()))
                            .appear(false),
                    )
                })
                .when(points_empty || !has_trend_data, |box_el| {
                    box_el.child(
                        div()
                            .pt(px(4.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(tr("usage.chart.noData", cx)),
                    )
                }),
        );

    let slices = build_model_slices(models, t, cx);
    let pie_card = div()
        .w(px(360.0))
        .flex_shrink_0()
        .p(px(14.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(t.fs_sm))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(tr("usage.chart.distribution", cx)),
        )
        .when(slices.is_empty(), |card| {
            card.child(
                div()
                    .h(px(210.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(tr("usage.chart.noModels", cx)),
            )
        })
        .when(!slices.is_empty(), |card| {
            let slices_legend = slices.clone();
            let pie = PieChart::new(slices)
                .id("usage-model-share-pie")
                .inner_radius_ratio(0.58)
                .pad_angle(0.03)
                .value(|s| s.value)
                .color(|s| s.color)
                .tooltip_name(|s| s.name.clone())
                .tooltip_value(|s, _, share| {
                    SharedString::from(format!(
                        "{} · {} calls ({:.1}%)",
                        format_compact_tokens(s.tokens),
                        s.calls,
                        share
                    ))
                })
                .appear(false);

            card.child(
                div()
                    .h(px(210.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().w(px(156.0)).h(px(156.0)).flex_shrink_0().child(pie))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(slices_legend.into_iter().map(|s| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .text_size(px(t.fs_xs))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .min_w(px(0.0))
                                            .flex_1()
                                            .child(
                                                div()
                                                    .w(px(8.0))
                                                    .h(px(8.0))
                                                    .rounded(px(RADIUS_SM))
                                                    .flex_shrink_0()
                                                    .bg(s.color),
                                            )
                                            .child(
                                                div()
                                                    .overflow_hidden()
                                                    .text_color(t.fg_2)
                                                    .child(s.name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_color(t.fg_3)
                                            .flex_shrink_0()
                                            .child(format!("{:.0}%", s.share_pct)),
                                    )
                            })),
                    ),
            )
        });

    div()
        .w_full()
        .flex()
        .gap(px(12.0))
        .child(trend_card)
        .child(pie_card)
}
