//! 右侧 Dock「模型榜单」视图实体：对齐 `ZhuYe-Pages` 与 `LLMLeaderboards` 方案。
//!
//! 展示「能力 / 调用成本」交互式最优前沿折线图与「自研综合能力榜（前 50 名）」。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::leaderboards::{
    DEFAULT_CACHE_TTL_SECS, DEFAULT_TOP_LIMIT, LeaderboardEndpointConfig, LeaderboardSnapshot,
    default_cache_dir, get_leaderboards_snapshot_with, load_cached_snapshot, top_ranked_models,
};

use super::leaderboards_chart::render_cost_chart_card;
use super::leaderboards_chart_paint::ProjectedCostDot;
use super::leaderboards_derive::{
    DerivedLeaderboards, LeaderboardSortMode, derive_leaderboards_view,
};
use super::leaderboards_detail::{render_lb_header, render_lb_notices};
use super::leaderboards_list::render_top50_card;
use crate::app::HostRuntime;
use crate::theme::tokens::RADIUS_MD;
use crate::ui::primitives::{pill_btn, theme, tr};

/// 榜单加载生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderboardLoadState {
    Idle,
    Loading,
    Ready,
    Error,
}

/// 右侧栏「模型榜单」独立实体视图。
pub struct LeaderboardsView {
    load_state: LeaderboardLoadState,
    snapshot: Option<LeaderboardSnapshot>,
    error_message: Option<String>,
    refresh_seq: u64,
    input_share_pct: f32,
    ratio_slider: Entity<SliderState>,
    pub(super) search_input: Entity<InputState>,
    search_query: String,
    selected_provider: Option<String>,
    sort_mode: LeaderboardSortMode,
    hovered_model_id: Option<String>,
    selected_model_id: Option<String>,
    expanded_model_id: Option<String>,
    derived: DerivedLeaderboards,
    chart_bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>>,
    projected_dots: Rc<RefCell<Vec<ProjectedCostDot>>>,
}

impl LeaderboardsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ratio_slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .step(5.0)
                .default_value(75.0)
        });
        let ph = tr("leaderboards.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));

        cx.subscribe(&ratio_slider, |this, _, ev: &SliderEvent, cx| {
            let val = match ev {
                SliderEvent::Change(v) | SliderEvent::Release(v) => v.end(),
            };
            let snapped = (val.round() / 5.0).round() * 5.0;
            let clamped = snapped.clamp(0.0, 100.0);
            if (clamped - this.input_share_pct).abs() > 0.1 {
                this.input_share_pct = clamped;
                this.recompute_derived();
                cx.notify();
            }
        })
        .detach();

        // `InputState::set_value`（含清空按钮与测试注入）不触发 `InputEvent::Change`，
        // 统一通过 `observe` 在文本实际变化时同步检索词。
        cx.observe(&search_input, |this, input, cx| {
            let next = input.read(cx).value().to_string();
            if next != this.search_query {
                this.search_query = next;
                this.recompute_derived();
                cx.notify();
            }
        })
        .detach();

        let mut this = Self {
            load_state: LeaderboardLoadState::Idle,
            snapshot: None,
            error_message: None,
            refresh_seq: 0,
            input_share_pct: 75.0,
            ratio_slider,
            search_input,
            search_query: String::new(),
            selected_provider: None,
            sort_mode: LeaderboardSortMode::Rank,
            hovered_model_id: None,
            selected_model_id: None,
            expanded_model_id: None,
            derived: DerivedLeaderboards::default(),
            chart_bounds_cell: Rc::new(Cell::new(None)),
            projected_dots: Rc::new(RefCell::new(Vec::new())),
        };

        // 生产运行时先读本地磁盘缓存秒开，再按 TTL 决定是否后台联网刷新；
        // `test-support` 无头测试跳过启动自动外网请求，保证单测离线确定性。
        if !cfg!(any(test, feature = "test-support")) {
            let cache_dir = default_cache_dir();
            let cached = load_cached_snapshot(cache_dir.as_deref(), DEFAULT_CACHE_TTL_SECS);
            let need_remote = match cached {
                Some((snap, is_stale)) => {
                    this.apply_snapshot(snap);
                    is_stale
                }
                None => true,
            };
            if need_remote {
                this.refresh(false, cx);
            }
        }
        this
    }

    /// 触发远程榜单拉取（`force = true` 时忽略 TTL 强制刷新）。
    pub fn refresh(&mut self, force: bool, cx: &mut Context<Self>) {
        self.refresh_with_config(
            LeaderboardEndpointConfig::default(),
            default_cache_dir(),
            DEFAULT_CACHE_TTL_SECS,
            force,
            cx,
        );
    }

    /// 使用可注入端点与缓存目录异步拉取快照（供测试与自定义源复用）。
    pub fn refresh_with_config(
        &mut self,
        cfg: LeaderboardEndpointConfig,
        cache_dir: Option<PathBuf>,
        ttl_secs: u64,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.refresh_seq = self.refresh_seq.saturating_add(1);
        let req_seq = self.refresh_seq;
        self.load_state = LeaderboardLoadState::Loading;
        self.error_message = None;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    get_leaderboards_snapshot_with(&cfg, cache_dir.as_deref(), ttl_secs, force)
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.refresh_seq != req_seq {
                    return;
                }
                match res {
                    Ok(Ok(snap)) => this.apply_snapshot(snap),
                    Ok(Err(err)) => {
                        if this.snapshot.is_some() {
                            this.load_state = LeaderboardLoadState::Ready;
                        } else {
                            this.load_state = LeaderboardLoadState::Error;
                        }
                        this.error_message = Some(err.msg);
                    }
                    Err(join_err) => {
                        if this.snapshot.is_none() {
                            this.load_state = LeaderboardLoadState::Error;
                        }
                        this.error_message = Some(join_err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 供无头 GPUI 集成测试直接注入榜单快照。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_snapshot_for_test(&mut self, snap: LeaderboardSnapshot, cx: &mut Context<Self>) {
        self.apply_snapshot(snap);
        cx.notify();
    }

    /// 更新输入比例（供滑块回调或测试验证成本重算）。
    pub fn set_input_share_pct(&mut self, pct: f32, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = pct.round().clamp(0.0, 100.0);
        self.input_share_pct = clamped;
        self.ratio_slider
            .update(cx, |s, cx| s.set_value(clamped, window, cx));
        self.recompute_derived();
        cx.notify();
    }

    pub fn filtered_count(&self) -> usize {
        self.derived.filtered.len()
    }

    pub fn chart_points_count(&self) -> usize {
        self.derived.points.len()
    }

    pub fn frontier_ids(&self) -> Vec<String> {
        self.derived
            .points
            .iter()
            .filter(|p| p.is_frontier)
            .map(|p| p.canonical_id.clone())
            .collect()
    }

    pub(super) fn hovered_model_id(&self) -> Option<&str> {
        self.hovered_model_id.as_deref()
    }

    pub(super) fn set_hovered_model(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.hovered_model_id != id {
            self.hovered_model_id = id;
            cx.notify();
        }
    }

    pub(super) fn select_model_from_chart(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected_model_id.as_deref() == Some(id.as_str()) {
            self.selected_model_id = None;
            self.expanded_model_id = None;
        } else {
            self.selected_model_id = Some(id.clone());
            self.expanded_model_id = Some(id);
        }
        cx.notify();
    }

    pub(super) fn toggle_row_expanded(&mut self, id: String, cx: &mut Context<Self>) {
        if self.expanded_model_id.as_deref() == Some(id.as_str()) {
            self.expanded_model_id = None;
            self.selected_model_id = None;
        } else {
            self.expanded_model_id = Some(id.clone());
            self.selected_model_id = Some(id);
        }
        cx.notify();
    }

    pub(super) fn set_provider_filter(&mut self, provider: Option<String>, cx: &mut Context<Self>) {
        if self.selected_provider != provider {
            self.selected_provider = provider;
            self.recompute_derived();
            cx.notify();
        }
    }

    pub(super) fn set_sort_mode(&mut self, mode: LeaderboardSortMode, cx: &mut Context<Self>) {
        if self.sort_mode != mode {
            self.sort_mode = mode;
            self.recompute_derived();
            cx.notify();
        }
    }

    fn apply_snapshot(&mut self, mut snap: LeaderboardSnapshot) {
        snap.top_models = top_ranked_models(&snap.top_models, DEFAULT_TOP_LIMIT);
        self.error_message = snap.last_error.clone();
        self.snapshot = Some(snap);
        self.load_state = LeaderboardLoadState::Ready;
        self.recompute_derived();
    }

    fn recompute_derived(&mut self) {
        let Some(snap) = self.snapshot.as_ref() else {
            self.derived = DerivedLeaderboards::default();
            return;
        };
        self.derived = derive_leaderboards_view(
            snap,
            self.input_share_pct,
            &self.search_query,
            &mut self.selected_provider,
            self.sort_mode,
        );
    }
}

impl Render for LeaderboardsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let header = render_lb_header(self.snapshot.as_ref(), self.load_state, &t, cx);
        let notice = render_lb_notices(self.snapshot.as_ref(), &t, cx);

        let body = match (&self.snapshot, self.load_state) {
            (None, LeaderboardLoadState::Error) => div()
                .w_full()
                .p(px(14.0))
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
                        .text_color(t.danger)
                        .child(tr("leaderboards.error", cx)),
                )
                .when_some(self.error_message.as_ref(), |el, msg| {
                    el.child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(msg.clone()),
                    )
                })
                .child(
                    div().child(
                        pill_btn("lb-retry-btn", tr("leaderboards.retry", cx), true, &t)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(true, cx))),
                    ),
                )
                .into_any_element(),
            (None, _) => div()
                .w_full()
                .py(px(36.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_3)
                .child(tr("leaderboards.loading", cx))
                .into_any_element(),
            (Some(snap), _) => {
                let share = f64::from(self.input_share_pct) / 100.0;
                let chart_card = render_cost_chart_card(
                    &self.derived.points,
                    self.derived.bounds,
                    self.input_share_pct,
                    &self.ratio_slider,
                    self.hovered_model_id.as_deref(),
                    self.selected_model_id.as_deref(),
                    self.chart_bounds_cell.clone(),
                    self.projected_dots.clone(),
                    &t,
                    cx,
                );
                let list_card = render_top50_card(
                    &self.derived.filtered,
                    snap.top_models.len(),
                    &self.derived.providers,
                    self.selected_provider.as_deref(),
                    self.sort_mode,
                    share,
                    &self.search_input,
                    self.hovered_model_id.as_deref(),
                    self.selected_model_id.as_deref(),
                    self.expanded_model_id.as_deref(),
                    &t,
                    cx,
                );
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(chart_card)
                    .child(list_card)
                    .into_any_element()
            }
        };

        div()
            .id("lb-dock-scroll")
            .debug_selector(|| "lb-dock-scroll".into())
            .size_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(12.0))
            .child(header)
            .when_some(notice, |col, banner| col.child(banner))
            .child(body)
    }
}
