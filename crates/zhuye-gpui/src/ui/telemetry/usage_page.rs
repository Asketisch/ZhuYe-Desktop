//! 模型与会话 Token 用量统计、91 天活动热力图、实时用量表与费率卡视图（`NavRoute::Usage` + 设置 `usage` 档）。

use std::collections::BTreeSet;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::telemetry::{
    DailyActivityBucket, ModelUsage, RateCard, SessionStats,
};

use crate::stores::AgentStoreHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{format_compact_tokens, icon_btn, pill_btn, theme, tr};
use crate::ui::telemetry::usage_charts::{render_charts_row, render_global_kpis};

/// Usage 统计与费率卡视图实体。
pub struct UsagePageView {
    embedded: bool,
    trend_days: usize,
    session_id: Option<String>,
    stats: Option<SessionStats>,
    models: Vec<ModelUsage>,
    daily: Vec<DailyActivityBucket>,
    rate_cards: Vec<RateCard>,
}

impl UsagePageView {
    pub fn new(embedded: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            embedded,
            trend_days: 30,
            session_id: None,
            stats: None,
            models: Vec::new(),
            daily: Vec::new(),
            rate_cards: Vec::new(),
        };
        this.refresh(cx);
        let nav = NavController::entity(cx);
        cx.observe(&nav, |this, nav, cx| {
            let cur = &nav.read(cx).active_session_id;
            if *cur != this.session_id {
                this.refresh(cx);
                cx.notify();
            }
        })
        .detach();
        if let Some(handle) = cx.try_global::<AgentStoreHandle>().cloned() {
            let mut prev_total = handle
                .0
                .read(cx)
                .state
                .tokens
                .as_ref()
                .map(|t| t.session_total);
            cx.observe(&handle.0, move |this, store, cx| {
                let st = &store.read(cx).state;
                let cur_total = st.tokens.as_ref().map(|t| t.session_total);
                let sid_changed = st.loaded_session_id != this.session_id;
                if cur_total != prev_total || sid_changed {
                    prev_total = cur_total;
                    this.refresh(cx);
                    cx.notify();
                }
            })
            .detach();
        }
        this
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.session_id = NavController::entity(cx).read(cx).active_session_id.clone();
        self.stats = self
            .session_id
            .as_deref()
            .and_then(|id| services::telemetry::session_stats(id).ok().flatten());
        self.models = services::telemetry::all_model_usage();
        self.daily = services::telemetry::daily_activity_buckets();

        let mut model_names: BTreeSet<String> = BTreeSet::new();
        for m in &self.models {
            model_names.insert(m.model.clone());
        }
        if let Some(st) = &self.stats {
            for m in &st.per_model {
                model_names.insert(m.model.clone());
            }
        }
        if let Some(h) = cx.try_global::<AgentStoreHandle>()
            && let Some(tk) = &h.0.read(cx).state.tokens
        {
            for k in tk.by_model.keys() {
                model_names.insert(k.clone());
            }
        }
        let ordered: Vec<String> = model_names.into_iter().collect();
        self.rate_cards = services::telemetry::rate_cards(&ordered);
        cx.notify();
    }

    fn stat_card(label: &str, value: String, t: &ZhuyeTheme) -> gpui_kit::Div {
        div()
            .p(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg)
                    .child(value),
            )
    }

    fn fmt_cost(v: Option<f64>) -> String {
        v.map(|c| format!("${c:.4}")).unwrap_or_else(|| "—".into())
    }
}

impl Render for UsagePageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let pad = 20.0;
        let max_model_tok = self
            .models
            .iter()
            .map(|m| m.total_tokens)
            .max()
            .unwrap_or(1)
            .max(1);
        let live_by_model = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state.tokens.clone())
            .map(|tk| tk.by_model.into_iter().collect::<Vec<_>>())
            .unwrap_or_default();

        div()
            .id("usage-page-root")
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if self.embedded { t.bg_2 } else { t.bg })
            .child(
                div()
                    .px(px(pad))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.embedded, |row| {
                                row.child(
                                    icon_btn("usage-back", IconName::ArrowLeft, false, &t)
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                )
                            })
                            .child(
                                Icon::new(IconName::ChartPie)
                                    .size(px(16.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("nav.usage", cx)),
                            ),
                    )
                    .child(
                        pill_btn("usage-refresh", tr("common.refresh", cx), false, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .child(
                div()
                    .id("usage-scroll")
                    .debug_selector(|| "usage-scroll".into())
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .p(px(pad))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    // ① 全局汇总 KPI + 趋势折线图 & 模型占比饼图
                    .child(render_global_kpis(&self.models, &self.daily, &t, cx))
                    .child({
                        let weak = cx.entity().downgrade();
                        render_charts_row(
                            &self.daily,
                            &self.models,
                            self.trend_days,
                            &t,
                            cx,
                            move |days, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.trend_days = days;
                                    cx.notify();
                                });
                            },
                        )
                    })
                    // ② 当前会话统计卡
                    .when_some(self.stats.clone(), |d, st| {
                        let hit = st
                            .cache_hit_rate
                            .map(|r| format!("{:.1}%", r.clamp(0.0, 1.0) * 100.0))
                            .unwrap_or_else(|| "—".into());
                        d.child(
                            div()
                                .grid()
                                .grid_cols(4)
                                .gap(px(8.0))
                                .child(Self::stat_card(
                                    &tr("usage.modelCol", cx),
                                    st.model.clone(),
                                    &t,
                                ))
                                .child(Self::stat_card(
                                    &tr("usage.messagesCol", cx),
                                    st.message_count.to_string(),
                                    &t,
                                ))
                                .child(Self::stat_card(
                                    &tr("usage.inputTokensCol", cx),
                                    format_compact_tokens(st.input_tokens),
                                    &t,
                                ))
                                .child(Self::stat_card(
                                    &tr("usage.outputTokensCol", cx),
                                    format_compact_tokens(st.output_tokens),
                                    &t,
                                ))
                                .child(Self::stat_card(&tr("usage.cachedHitCol", cx), hit, &t))
                                .child(Self::stat_card(
                                    &tr("usage.compactionSavedCol", cx),
                                    format_compact_tokens(st.compaction_tokens_saved),
                                    &t,
                                ))
                                .child(Self::stat_card(
                                    &tr("usage.memoryRwCol", cx),
                                    format!("{}/{}", st.memory_reads, st.memory_writes),
                                    &t,
                                ))
                                .child(Self::stat_card(
                                    &tr("usage.costUsdCol", cx),
                                    Self::fmt_cost(st.cost_usd),
                                    &t,
                                )),
                        )
                    })
                    // ② 91 天活动热力图
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("usage.heatmap91", cx)),
                            )
                            .child(div().flex().flex_wrap().gap(px(3.0)).children(
                                self.daily.iter().map(|b| {
                                    let bg = match b.count {
                                        0 => t.fill,
                                        1..=2 => t.accent_soft,
                                        3..=5 => t.accent_line,
                                        _ => t.accent,
                                    };
                                    div().w(px(10.0)).h(px(10.0)).rounded(px(2.0)).bg(bg)
                                }),
                            )),
                    )
                    // ③ 全局按模型分布 + 实时累计
                    .when(!self.models.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("usage.cumulativeModels", cx)),
                                )
                                .children(self.models.iter().take(12).map(|m| {
                                    let ratio = ((m.total_tokens as f32 / max_model_tok as f32)
                                        * 100.0)
                                        .clamp(4.0, 100.0);
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.0))
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .text_size(px(t.fs_xs))
                                                .child(
                                                    div().text_color(t.fg_2).child(m.model.clone()),
                                                )
                                                .child(div().text_color(t.fg_3).child(format!(
                                                    "{} calls · {} tok · {}",
                                                    m.calls,
                                                    format_compact_tokens(m.total_tokens),
                                                    Self::fmt_cost(m.cost_usd)
                                                ))),
                                        )
                                        .child(
                                            div()
                                                .h(px(5.0))
                                                .w_full()
                                                .rounded(px(3.0))
                                                .bg(t.fill)
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(gpui_kit::relative(ratio / 100.0))
                                                        .rounded(px(3.0))
                                                        .bg(t.accent),
                                                ),
                                        )
                                })),
                        )
                    })
                    // ④ Live 实时会话用量 + 定价费率卡
                    .when(!live_by_model.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("usage.liveSession", cx)),
                                )
                                .children(live_by_model.into_iter().map(|(model, b)| {
                                    div()
                                        .flex()
                                        .justify_between()
                                        .text_size(px(t.fs_xs))
                                        .child(div().text_color(t.fg_2).child(model))
                                        .child(div().text_color(t.fg_3).child(format!(
                                            "{} calls · {} · ${:.4}",
                                            b.calls,
                                            format_compact_tokens(b.total),
                                            b.cost_usd
                                        )))
                                })),
                        )
                    })
                    .when(!self.rate_cards.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(12.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.surface)
                                .border_1()
                                .border_color(t.line)
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("usage.rateCards", cx)),
                                )
                                .children(self.rate_cards.iter().map(|rc| {
                                    let price_str = if rc.priced {
                                        format!(
                                            "in={} out={} cache_r={}",
                                            rc.input_price
                                                .map(|p| format!("${p:.2}"))
                                                .unwrap_or_else(|| "—".into()),
                                            rc.output_price
                                                .map(|p| format!("${p:.2}"))
                                                .unwrap_or_else(|| "—".into()),
                                            rc.cache_read_price
                                                .map(|p| format!("${p:.2}"))
                                                .unwrap_or_else(|| "—".into()),
                                        )
                                    } else {
                                        "未内置定价".into()
                                    };
                                    div()
                                        .flex()
                                        .justify_between()
                                        .text_size(px(t.fs_xs))
                                        .child(div().text_color(t.fg_2).child(rc.model.clone()))
                                        .child(div().text_color(t.fg_4).child(price_str))
                                })),
                        )
                    }),
            )
    }
}
