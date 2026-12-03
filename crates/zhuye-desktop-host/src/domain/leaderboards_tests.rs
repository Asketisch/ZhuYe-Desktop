//! 模型榜单领域算法与截断逻辑单元测试（对齐 `ZhuYe-Pages` 数学测试集）。

use super::leaderboards::{
    DEFAULT_TOP_LIMIT, LeaderboardEconomics, LeaderboardModel, chart_bounds, compute_cost_points,
    top_ranked_models, weighted_cost,
};

fn make_model(
    id: &str,
    rank: Option<u32>,
    score: Option<f64>,
    input: Option<f64>,
    output: Option<f64>,
) -> LeaderboardModel {
    LeaderboardModel {
        canonical_id: id.to_string(),
        display_name: id.to_string(),
        provider: "TestLab".to_string(),
        composite_rank: rank,
        composite_score: score,
        pillars_covered: if rank.is_some() { 3 } else { 1 },
        economics: LeaderboardEconomics {
            input_usd_1m: input,
            output_usd_1m: output,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn top_ranked_models_filters_unranked_and_truncates_to_50() {
    let mut models = Vec::new();
    // 故意倒序插入 60 名正式模型 + 5 名未进入正式排名的单支柱模型。
    for rank in (1..=60).rev() {
        models.push(make_model(
            &format!("model-{rank:02}"),
            Some(rank),
            Some(100.0 - rank as f64 * 0.5),
            Some(1.0),
            Some(4.0),
        ));
    }
    for i in 0..5 {
        models.push(make_model(
            &format!("unranked-{i}"),
            None,
            Some(99.9),
            Some(0.5),
            Some(1.0),
        ));
    }

    let top = top_ranked_models(&models, DEFAULT_TOP_LIMIT);
    assert_eq!(top.len(), 50);
    assert_eq!(top.first().unwrap().composite_rank, Some(1));
    assert_eq!(top.last().unwrap().composite_rank, Some(50));
    assert!(top.iter().all(|m| m.composite_rank.is_some()));
}

#[test]
fn weighted_cost_uses_selected_input_share() {
    assert!((weighted_cost(2.0, 10.0, 0.75) - 4.0).abs() < 1e-9);
    assert!((weighted_cost(2.0, 10.0, 0.50) - 6.0).abs() < 1e-9);
    assert!((weighted_cost(2.0, 10.0, 1.0) - 2.0).abs() < 1e-9);
    assert!((weighted_cost(2.0, 10.0, 0.0) - 10.0).abs() < 1e-9);
}

#[test]
fn pareto_frontier_keeps_ties_and_drops_dominated_models() {
    let models = vec![
        make_model("a", Some(2), Some(80.0), Some(1.0), Some(1.0)),
        make_model("b", Some(3), Some(80.0), Some(1.0), Some(1.0)),
        make_model("c", Some(4), Some(80.0), Some(2.0), Some(2.0)),
        make_model("d", Some(1), Some(90.0), Some(2.0), Some(2.0)),
        make_model("e", Some(5), Some(70.0), Some(1.0), Some(1.0)),
        // 缺少输出价格或为负值时不应进入成本点集。
        make_model("missing-out", Some(6), Some(95.0), Some(0.1), None),
        make_model("negative-in", Some(7), Some(95.0), Some(-1.0), Some(1.0)),
    ];

    let pts = compute_cost_points(&models, 0.75);
    assert_eq!(pts.len(), 5);
    let frontier_ids: Vec<&str> = pts
        .iter()
        .filter(|p| p.is_frontier)
        .map(|p| p.canonical_id.as_str())
        .collect();
    assert_eq!(frontier_ids, vec!["a", "b", "d"]);
}

#[test]
fn chart_bounds_rounds_to_tens_with_safe_clamping() {
    let models = vec![
        make_model("low", Some(2), Some(42.3), Some(0.5), Some(1.5)),
        make_model("high", Some(1), Some(96.4), Some(3.0), Some(15.0)),
    ];
    let pts = compute_cost_points(&models, 0.75);
    let bounds = chart_bounds(&pts);
    assert!((bounds.min_score - 30.0).abs() < 1e-9);
    assert!((bounds.max_score - 100.0).abs() < 1e-9);
    assert!((bounds.max_cost - 6.0).abs() < 1e-9);
}
