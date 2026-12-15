//! 「自研综合能力榜（前 50 名）」工具条与排名列表渲染。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::leaderboards::{LeaderboardModel, weighted_cost};

use super::leaderboards_chart_paint::fmt_cost;
use super::leaderboards_derive::LeaderboardSortMode;
use super::leaderboards_detail::render_expanded_detail;
use super::{LEADERBOARDS_WEB_URL, LeaderboardsView};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr};
use crate::ui::settings::provider_icons::render_leaderboard_provider_icon;

/// 渲染「自研综合能力榜（前 50 名）」主卡片（检索、厂商筛选、排序与可展开明细）。
#[allow(clippy::too_many_arguments)]
pub(super) fn render_top50_card(
    filtered: &[LeaderboardModel],
    total_top50: usize,
    providers: &[(String, usize)],
    selected_provider: Option<&str>,
    sort_mode: LeaderboardSortMode,
    input_share: f64,
    search_input: &Entity<InputState>,
    hovered_id: Option<&str>,
    selected_id: Option<&str>,
    expanded_id: Option<&str>,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let count_badge = if filtered.len() == total_top50 {
        format!("TOP {total_top50}")
    } else {
        format!("{} / {total_top50}", filtered.len())
    };

    div()
        .id("lb-top50-card")
        .debug_selector(|| "lb-top50-card".into())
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
                        .child(tr("leaderboards.top50Title", cx)),
                )
                .child(badge_pill(count_badge, t.accent_soft, t.accent, t)),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div().flex_1().min_w(px(130.0)).child(
                        Input::new(search_input).cleanable(true).small().prefix(
                            Icon::new(IconName::Search)
                                .size(px(12.0))
                                .text_color(t.fg_4),
                        ),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(sort_btn(
                            "lb-sort-rank",
                            tr("leaderboards.sortRank", cx),
                            LeaderboardSortMode::Rank,
                            sort_mode,
                            t,
                            cx,
                        ))
                        .child(sort_btn(
                            "lb-sort-score",
                            tr("leaderboards.sortScore", cx),
                            LeaderboardSortMode::Score,
                            sort_mode,
                            t,
                            cx,
                        ))
                        .child(sort_btn(
                            "lb-sort-cost",
                            tr("leaderboards.sortCost", cx),
                            LeaderboardSortMode::WeightedCost,
                            sort_mode,
                            t,
                            cx,
                        )),
                ),
        )
        .when(!providers.is_empty(), |card| {
            card.child(render_provider_chips(
                providers,
                total_top50,
                selected_provider,
                t,
                cx,
            ))
        })
        .child(if filtered.is_empty() {
            div()
                .py(px(20.0))
                .flex()
                .justify_center()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_4)
                .child(tr("leaderboards.emptyFilter", cx))
                .into_any_element()
        } else {
            div()
                .id("lb-top50-list")
                .debug_selector(|| "lb-top50-list".into())
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .children(filtered.iter().map(|model| {
                    let is_hovered = hovered_id == Some(model.canonical_id.as_str());
                    let is_selected = selected_id == Some(model.canonical_id.as_str());
                    let is_expanded = expanded_id == Some(model.canonical_id.as_str());
                    render_model_row(
                        model,
                        input_share,
                        is_hovered,
                        is_selected,
                        is_expanded,
                        t,
                        cx,
                    )
                }))
                .into_any_element()
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs - 0.5))
                        .text_color(t.fg_4)
                        .child(tr("leaderboards.methodNote", cx)),
                )
                .child(
                    div()
                        .id("lb-web-footer-link")
                        .debug_selector(|| "lb-web-footer-link".into())
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(t.fs_xs - 0.5))
                        .text_color(t.fg_3)
                        .child(tr("leaderboards.moreModelsGuide", cx))
                        .child(
                            Link::new("lb-web-footer-anchor")
                                .text_size(px(t.fs_xs - 0.5))
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .on_click(|_, _, cx| {
                                    crate::os::open_safe_external_url(LEADERBOARDS_WEB_URL, cx);
                                })
                                .child(LEADERBOARDS_WEB_URL)
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .size(px(11.0))
                                        .text_color(t.accent),
                                ),
                        ),
                ),
        )
}

fn sort_btn(
    id: &'static str,
    label: String,
    mode: LeaderboardSortMode,
    current: LeaderboardSortMode,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    pill_btn(id, label, current == mode, t)
        .on_click(cx.listener(move |this, _, _, cx| this.set_sort_mode(mode, cx)))
}

fn render_provider_chips(
    providers: &[(String, usize)],
    total: usize,
    selected_provider: Option<&str>,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(4.0))
        .child(
            pill_btn(
                "lb-prov-all",
                format!("{} ({total})", tr("leaderboards.allProviders", cx)),
                selected_provider.is_none(),
                t,
            )
            .on_click(cx.listener(|this, _, _, cx| this.set_provider_filter(None, cx))),
        )
        .children(providers.iter().map(|(prov, count)| {
            let active = selected_provider == Some(prov.as_str());
            let prov_owned = prov.clone();
            pill_btn(
                SharedString::from(format!("lb-prov-{prov}")),
                format!("{prov} ({count})"),
                active,
                t,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_provider_filter(Some(prov_owned.clone()), cx);
            }))
        }))
}

fn render_model_row(
    model: &LeaderboardModel,
    input_share: f64,
    is_hovered: bool,
    is_selected: bool,
    is_expanded: bool,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> AnyElement {
    let cid = model.canonical_id.clone();
    let cid_hover = cid.clone();
    let cid_click = cid.clone();
    let row_id = SharedString::from(format!("lb-row-{cid}"));
    let debug_id = row_id.clone();

    let rank = model.composite_rank.unwrap_or(0);
    let score = model.composite_score.unwrap_or(0.0);
    let weighted = model
        .economics
        .input_usd_1m
        .zip(model.economics.output_usd_1m)
        .filter(|(i, o)| i.is_finite() && o.is_finite() && *i >= 0.0 && *o >= 0.0)
        .map(|(i, o)| weighted_cost(i, o, input_share));

    let is_top3 = (1..=3).contains(&rank);
    let rank_bg = if is_top3 { t.accent_soft } else { t.fill };
    let rank_fg = if is_top3 { t.accent } else { t.fg_3 };
    let hover_bg = t.fill;
    let row_bg = if is_selected || is_expanded {
        t.surface_2
    } else if is_hovered {
        t.fill
    } else {
        t.bg
    };
    let border_col = if is_selected || is_hovered {
        t.accent_line
    } else {
        t.line
    };

    div()
        .id(row_id)
        .debug_selector(move || debug_id.to_string())
        .w_full()
        .rounded(px(RADIUS_MD))
        .bg(row_bg)
        .border_1()
        .border_color(border_col)
        .px(px(8.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.set_hovered_model(Some(cid_hover.clone()), cx);
            } else if this.hovered_model_id() == Some(cid_hover.as_str()) {
                this.set_hovered_model(None, cx);
            }
        }))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_row_expanded(cid_click.clone(), cx);
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(30.0))
                        .flex_shrink_0()
                        .py(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .bg(rank_bg)
                        .flex()
                        .justify_center()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(rank_fg)
                        .child(format!("#{rank:02}")),
                )
                .child(render_leaderboard_provider_icon(
                    &model.provider,
                    &model.display_name,
                    20.0,
                    t,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .overflow_hidden()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(if model.display_name.trim().is_empty() {
                                    model.canonical_id.clone()
                                } else {
                                    model.display_name.clone()
                                }),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(format!(
                                    "{} · {}/4 {}",
                                    model.provider,
                                    model.pillars_covered,
                                    tr("leaderboards.pillars", cx)
                                )),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .text_color(if is_top3 { t.accent } else { t.fg })
                                .child(format!("{score:.2}")),
                        )
                        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(
                            match weighted {
                                Some(c) => format!("${}/1M", fmt_cost(c)),
                                None => "—".to_string(),
                            },
                        )),
                )
                .child(
                    Icon::new(if is_expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(12.0))
                    .text_color(t.fg_4),
                ),
        )
        .when(is_expanded, |row| {
            row.child(render_expanded_detail(model, t, cx))
        })
        .into_any_element()
}
