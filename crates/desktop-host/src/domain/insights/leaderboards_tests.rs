//! 模型榜单领域算法与截断逻辑单元测试（对齐 `ZhuYe-Pages` 数学测试集）。

use super::leaderboards::{
    DEFAULT_TOP_LIMIT, DataOrigin, LeaderboardEconomics, LeaderboardModel, build_snapshot,
    chart_bounds, compute_cost_points, parse_manifest_bytes, parse_unified_bytes,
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

#[test]
fn parse_unified_and_manifest_validate_required_schema() {
    let bad_unified =
        serde_json::to_vec(&serde_json::json!({ "schema_version": "2.0.0" })).unwrap();
    assert!(parse_unified_bytes(&bad_unified).is_err());
    assert!(parse_unified_bytes(b"not-json").is_err());

    let ok_unified = serde_json::to_vec(&serde_json::json!({
        "schema_version": "2.0.0",
        "generated_at": "2026-12-03T10:00:00Z",
        "model_count": 2,
        "ranked_composite_count": 1,
        "models": [{ "canonical_id": "m1", "display_name": "M1", "composite_rank": 1 }]
    }))
    .unwrap();
    let parsed_u = parse_unified_bytes(&ok_unified).expect("valid unified");
    assert_eq!(parsed_u.models.len(), 1);

    let bad_manifest = serde_json::to_vec(&serde_json::json!({ "generated_at": "x" })).unwrap();
    assert!(parse_manifest_bytes(&bad_manifest).is_err());

    let ok_manifest = serde_json::to_vec(&serde_json::json!({
        "generated_at": "2026-12-03T11:00:00Z",
        "sources": [
            { "id": "a", "status": "ok" },
            { "id": "b", "status": "stale" },
            { "id": "c", "status": "error" },
            { "id": "d", "status": "empty" }
        ]
    }))
    .unwrap();
    let parsed_m = parse_manifest_bytes(&ok_manifest).expect("valid manifest");
    assert_eq!(parsed_m.sources.len(), 4);
}

#[test]
fn build_snapshot_truncates_top50_and_collects_unhealthy_manifest_sources() {
    let mut unified = parse_unified_bytes(
        &serde_json::to_vec(&serde_json::json!({
            "model_count": 0,
            "ranked_composite_count": 0,
            "models": (1..=55).rev().map(|r| serde_json::json!({
                "canonical_id": format!("id-{r}"),
                "display_name": format!("D-{r}"),
                "composite_rank": r,
                "composite_score": 100.0 - r as f64 * 0.5,
            })).collect::<Vec<_>>()
        }))
        .unwrap(),
    )
    .unwrap();
    unified.generated_at = None;
    let manifest = parse_manifest_bytes(
        &serde_json::to_vec(&serde_json::json!({
            "generated_at": "2026-12-03T12:00:00Z",
            "sources": [
                { "id": "ok-src", "status": "ok" },
                { "id": "stale-src", "status": "stale" },
                { "id": "err-src", "status": "error" },
                { "id": "empty-src", "status": "empty" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    let snap = build_snapshot(
        &unified,
        Some(&manifest),
        1_764_756_000,
        DataOrigin::RemoteProxy,
        false,
        None,
    );
    assert_eq!(snap.top_models.len(), 50);
    assert_eq!(snap.top_models[0].canonical_id, "id-1");
    assert_eq!(snap.ranked_total, 55);
    assert_eq!(snap.model_total, 55);
    assert_eq!(snap.generated_at.as_deref(), Some("2026-12-03T12:00:00Z"));
    let stale_ids: Vec<&str> = snap.stale_sources.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(stale_ids, vec!["stale-src", "err-src", "empty-src"]);
}
