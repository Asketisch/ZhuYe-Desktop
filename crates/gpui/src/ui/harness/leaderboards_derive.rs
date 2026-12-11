//! 模型榜单前 50 名派生排序、筛选与时间格式化辅助函数。

use std::collections::BTreeMap;

use zhuye_desktop_host::services::leaderboards::{
    ChartAxisBounds, CostCapabilityPoint, LeaderboardModel, LeaderboardSnapshot, chart_bounds,
    compute_cost_points, weighted_cost,
};

/// 前 50 名列表排序口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderboardSortMode {
    Rank,
    Score,
    WeightedCost,
}

/// 缓存后的前 50 名视图派生数据（免去渲染期重复筛选排序）。
pub(super) struct DerivedLeaderboards {
    pub points: Vec<CostCapabilityPoint>,
    pub bounds: ChartAxisBounds,
    pub filtered: Vec<LeaderboardModel>,
    pub providers: Vec<(String, usize)>,
}

impl Default for DerivedLeaderboards {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            bounds: chart_bounds(&[]),
            filtered: Vec::new(),
            providers: Vec::new(),
        }
    }
}

/// 基于快照、输入比例、检索串、厂商与排序口径重算图/表派生结果。
pub(super) fn derive_leaderboards_view(
    snap: &LeaderboardSnapshot,
    input_share_pct: f32,
    search_query: &str,
    selected_provider: &mut Option<String>,
    sort_mode: LeaderboardSortMode,
) -> DerivedLeaderboards {
    let share = f64::from(input_share_pct) / 100.0;
    let top50 = &snap.top_models;
    let points = compute_cost_points(top50, share);
    let bounds = chart_bounds(&points);

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for m in top50 {
        if !m.provider.trim().is_empty() {
            *counts.entry(m.provider.clone()).or_insert(0) += 1;
        }
    }
    let mut providers: Vec<(String, usize)> = counts.into_iter().collect();
    providers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    if let Some(sel) = selected_provider.as_deref()
        && !providers.iter().any(|(p, _)| p == sel)
    {
        *selected_provider = None;
    }

    let q = search_query.trim().to_ascii_lowercase();
    let mut filtered: Vec<LeaderboardModel> = top50
        .iter()
        .filter(|m| {
            if let Some(prov) = selected_provider.as_deref()
                && m.provider != prov
            {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            m.display_name.to_ascii_lowercase().contains(&q)
                || m.canonical_id.to_ascii_lowercase().contains(&q)
                || m.provider.to_ascii_lowercase().contains(&q)
        })
        .cloned()
        .collect();

    match sort_mode {
        LeaderboardSortMode::Rank => filtered.sort_by(|a, b| {
            a.composite_rank
                .unwrap_or(u32::MAX)
                .cmp(&b.composite_rank.unwrap_or(u32::MAX))
        }),
        LeaderboardSortMode::Score => filtered.sort_by(|a, b| {
            b.composite_score
                .unwrap_or(0.0)
                .total_cmp(&a.composite_score.unwrap_or(0.0))
                .then_with(|| {
                    a.composite_rank
                        .unwrap_or(u32::MAX)
                        .cmp(&b.composite_rank.unwrap_or(u32::MAX))
                })
        }),
        LeaderboardSortMode::WeightedCost => filtered.sort_by(|a, b| {
            let ca = a
                .economics
                .input_usd_1m
                .zip(a.economics.output_usd_1m)
                .map(|(i, o)| weighted_cost(i, o, share))
                .unwrap_or(f64::INFINITY);
            let cb = b
                .economics
                .input_usd_1m
                .zip(b.economics.output_usd_1m)
                .map(|(i, o)| weighted_cost(i, o, share))
                .unwrap_or(f64::INFINITY);
            ca.total_cmp(&cb).then_with(|| {
                a.composite_rank
                    .unwrap_or(u32::MAX)
                    .cmp(&b.composite_rank.unwrap_or(u32::MAX))
            })
        }),
    }

    DerivedLeaderboards {
        points,
        bounds,
        filtered,
        providers,
    }
}

pub(super) fn format_utc_stamp(raw: &str) -> String {
    raw.replace('T', " ").replace("+00:00", " UTC")
}
