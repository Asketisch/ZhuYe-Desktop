//! 模型榜单单行展开后的四大评测支柱进度、子榜原始得分与经济性明细面板。

use gpui_kit::component::link::Link;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Context, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::leaderboards::{
    DataOrigin, LeaderboardModel, LeaderboardSnapshot,
};

use super::leaderboards_chart_paint::fmt_cost;
use super::leaderboards_derive::format_utc_stamp;
use super::{LEADERBOARDS_WEB_URL, LeaderboardLoadState, LeaderboardsView};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, icon_btn_tip, tr, tr_vars, with_tooltip};

const SUMMARY_BOARDS: &[(&str, &str)] = &[
    ("arena_text", "Arena Text"),
    ("arena_coding", "Arena Code"),
    ("arena_vision", "Arena Vision"),
    ("arena_agent", "Arena Agent"),
    ("livebench", "LiveBench"),
    ("llm2014_logic", "LLM2014 Logic"),
    ("llm2014_code", "LLM2014 Code"),
    ("rank_hle", "HLE"),
];

const PILLAR_DEFS: &[(&str, &str)] = &[
    ("human_preference", "leaderboards.pillarHuman"),
    ("objective_agentic", "leaderboards.pillarObjective"),
    ("private_rolling", "leaderboards.pillarPrivate"),
    ("frontier_exam", "leaderboards.pillarFrontier"),
];

/// 渲染榜单行展开后的支柱明细、子榜分数与 API / 订阅套餐经济性行。
pub(super) fn render_expanded_detail(
    model: &LeaderboardModel,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let mut pillar_rows = Vec::new();
    for &(key, label_key) in PILLAR_DEFS {
        if let Some(Some(val)) = model.pillar_scores.get(key) {
            pillar_rows.push((tr(label_key, cx), *val));
        }
    }

    let mut sub_boards = Vec::new();
    for &(board_id, board_name) in SUMMARY_BOARDS {
        if let Some(Some(sc)) = model.scores.get(board_id) {
            let rk = model.ranks.get(board_id).and_then(|v| *v);
            sub_boards.push((board_name, *sc, rk));
        }
    }

    let econ = &model.economics;
    let api_line = match (econ.input_usd_1m, econ.output_usd_1m) {
        (Some(inp), Some(out)) => {
            let src = econ
                .input_price_source
                .as_deref()
                .or(econ.output_price_source.as_deref())
                .unwrap_or("—");
            format!(
                "{}: ${} / ${} ({src})",
                tr("leaderboards.apiPrice", cx),
                fmt_cost(inp),
                fmt_cost(out)
            )
        }
        _ => format!("{}: —", tr("leaderboards.apiPrice", cx)),
    };

    let detail_cid = model.canonical_id.clone();
    div()
        .id(SharedString::from(format!(
            "lb-row-detail-{}",
            model.canonical_id
        )))
        .debug_selector(move || format!("lb-row-detail-{detail_cid}"))
        .pt(px(6.0))
        .border_t_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .when(!pillar_rows.is_empty(), |box_el| {
            box_el.child(div().grid().grid_cols(2).gap(px(6.0)).children(
                pillar_rows.into_iter().map(|(label, val)| {
                    let pct = val.clamp(0.0, 100.0) as f32;
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(t.fs_xs))
                                .child(div().text_color(t.fg_3).child(label))
                                .child(div().text_color(t.fg_2).child(format!("{val:.1}"))),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(3.5))
                                .rounded(px(99.0))
                                .bg(t.fill)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui_kit::relative(pct / 100.0))
                                        .bg(t.accent),
                                ),
                        )
                }),
            ))
        })
        .when(!sub_boards.is_empty(), |box_el| {
            box_el.child(div().flex().flex_wrap().gap(px(4.0)).children(
                sub_boards.into_iter().map(|(name, sc, rk)| {
                    let text = match rk {
                        Some(r) => format!("{name}: {sc:.1} (#{r})"),
                        None => format!("{name}: {sc:.1}"),
                    };
                    badge_pill(text, t.fill, t.fg_2, t)
                }),
            ))
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(api_line)
                .when_some(econ.tokens_per_sec, |row, tps| {
                    row.child(format!(
                        "{}: {tps:.1} tok/s",
                        tr("leaderboards.throughput", cx)
                    ))
                })
                .when_some(econ.best_sub_usd_1m, |row, sub| {
                    let plan = econ.best_sub_plan.as_deref().unwrap_or("—");
                    row.child(format!(
                        "{}: {} (${}/1M)",
                        tr("leaderboards.bestPlan", cx),
                        plan,
                        fmt_cost(sub)
                    ))
                }),
        )
}

/// 渲染模型榜单顶部状态栏（更新时间、来源标签、刷新按钮）。
pub(super) fn render_lb_header(
    snapshot: Option<&LeaderboardSnapshot>,
    load_state: LeaderboardLoadState,
    t: &ZhuyeTheme,
    cx: &mut Context<LeaderboardsView>,
) -> gpui_kit::Div {
    let updated = snapshot
        .and_then(|s| s.generated_at.as_deref())
        .map(format_utc_stamp)
        .unwrap_or_else(|| "—".to_string());
    let origin_label = snapshot.map(|s| match s.origin {
        DataOrigin::RemoteProxy => tr("leaderboards.originProxy", cx),
        DataOrigin::RemoteDirect => tr("leaderboards.originDirect", cx),
        DataOrigin::DiskCache => tr("leaderboards.originCache", cx),
    });
    let loading = load_state == LeaderboardLoadState::Loading;

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_md))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("leaderboards.title", cx)),
                        )
                        .when_some(origin_label, |row, lbl| {
                            row.child(badge_pill(lbl, t.fill, t.fg_3, t))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr_vars("leaderboards.updatedAt", &[("time", updated)], cx)),
                        )
                        .child(with_tooltip(
                            div()
                                .id("lb-web-header-link")
                                .debug_selector(|| "lb-web-header-link".into())
                                .child(
                                    Link::new("lb-web-header-anchor")
                                        .text_size(px(t.fs_xs))
                                        .flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .on_click(|_, _, cx| {
                                            crate::os::open_safe_external_url(
                                                LEADERBOARDS_WEB_URL,
                                                cx,
                                            );
                                        })
                                        .child(tr("leaderboards.fullSiteLink", cx))
                                        .child(
                                            Icon::new(IconName::ExternalLink)
                                                .size(px(11.0))
                                                .text_color(t.accent),
                                        ),
                                ),
                            LEADERBOARDS_WEB_URL,
                        )),
                ),
        )
        .child(
            icon_btn_tip(
                "dock-lb-refresh",
                IconName::RefreshCw,
                loading,
                tr("common.refresh", cx),
                t,
            )
            .on_click(cx.listener(|this, _, _, cx| this.refresh(true, cx))),
        )
}

/// 渲染离线缓存降级或部分来源沿用旧快照的提示横幅。
pub(super) fn render_lb_notices(
    snapshot: Option<&LeaderboardSnapshot>,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<gpui_kit::Div> {
    let snap = snapshot?;
    let mut lines = Vec::new();
    if snap.using_stale_cache {
        lines.push(tr("leaderboards.staleCache", cx));
    }
    if !snap.stale_sources.is_empty() {
        let names: Vec<String> = snap
            .stale_sources
            .iter()
            .map(|s| {
                if s.name_zh.is_empty() {
                    s.name.clone()
                } else {
                    s.name_zh.clone()
                }
            })
            .collect();
        lines.push(tr_vars(
            "leaderboards.staleSources",
            &[("sources", names.join(" · "))],
            cx,
        ));
    }
    if lines.is_empty() {
        return None;
    }
    Some(
        div()
            .w_full()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(RADIUS_SM))
            .bg(t.warn_bg)
            .border_1()
            .border_color(t.line)
            .flex()
            .items_start()
            .gap(px(6.0))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(13.0))
                    .text_color(t.warn),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(t.fs_xs))
                    .text_color(t.warn)
                    .child(lines.join(" · ")),
            ),
    )
}
