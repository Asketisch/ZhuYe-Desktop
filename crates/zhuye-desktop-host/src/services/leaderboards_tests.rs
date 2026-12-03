//! 模型榜单服务层 `wiremock` 集成测试：验证代理优先、原始地址回退、TTL 命中与离线旧缓存降级。

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::leaderboards::{
    DataOrigin, LeaderboardEndpointConfig, get_leaderboards_snapshot_with, load_cached_snapshot,
};

fn sample_unified_json(count: usize) -> serde_json::Value {
    let models: Vec<_> = (1..=count)
        .map(|rank| {
            json!({
                "canonical_id": format!("model-{rank:02}"),
                "display_name": format!("Model {rank:02}"),
                "provider": if rank % 2 == 0 { "OpenAI" } else { "Google" },
                "composite_rank": rank,
                "composite_score": 98.0 - rank as f64 * 0.4,
                "pillars_covered": 3,
                "pillar_scores": { "human_preference": 92.0, "objective_agentic": 90.0 },
                "appearances": 5,
                "scores": { "arena_text": 1500.0, "livebench": 85.0 },
                "ranks": { "arena_text": rank, "livebench": rank },
                "economics": {
                    "input_usd_1m": 1.0 + rank as f64 * 0.1,
                    "output_usd_1m": 5.0 + rank as f64 * 0.2,
                    "input_price_source": "rank_agent",
                    "output_price_source": "rank_agent"
                }
            })
        })
        .collect();
    json!({
        "schema_version": "2.0.0",
        "generated_at": "2026-12-03T10:00:00+00:00",
        "model_count": count,
        "ranked_composite_count": count,
        "models": models
    })
}

fn sample_manifest_json(stale_status: &str) -> serde_json::Value {
    json!({
        "schema_version": "2.0.0",
        "generated_at": "2026-12-03T10:00:00+00:00",
        "sources": [
            {
                "id": "arena_text",
                "name": "Arena Text",
                "name_zh": "Arena 文本榜",
                "include_in_composite": true,
                "status": "ok"
            },
            {
                "id": "livebench",
                "name": "LiveBench 2.0",
                "name_zh": "LiveBench 2.0",
                "include_in_composite": true,
                "status": stale_status
            }
        ]
    })
}

#[tokio::test]
async fn proxy_succeeds_without_hitting_direct_fallback_and_caches_top50() {
    let proxy_srv = MockServer::start().await;
    let raw_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/https://raw.test/data/api/v1/unified_models.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_unified_json(55)))
        .expect(1)
        .mount(&proxy_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/https://raw.test/data/api/v1/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_manifest_json("stale")))
        .expect(1)
        .mount(&proxy_srv)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&raw_srv)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let proxy_only_cfg = LeaderboardEndpointConfig {
        proxy_prefix: Some(format!("{}/", proxy_srv.uri())),
        raw_base: "https://raw.test/data".to_string(),
        timeout: Duration::from_secs(2),
    };
    let snap = get_leaderboards_snapshot_with(&proxy_only_cfg, Some(tmp.path()), 3600, true)
        .await
        .expect("proxy fetch succeeds");

    assert_eq!(snap.origin, DataOrigin::RemoteProxy);
    assert!(!snap.using_stale_cache);
    assert_eq!(snap.ranked_total, 55);
    assert_eq!(snap.top_models.len(), 50);
    assert_eq!(snap.stale_sources.len(), 1);
    assert_eq!(snap.stale_sources[0].id, "livebench");

    // 确认已落盘至本地缓存，TTL 期内再次拉取走缓存且零网络请求。
    let (cached, is_stale) = load_cached_snapshot(Some(tmp.path()), 3600).unwrap();
    assert!(!is_stale);
    assert_eq!(cached.top_models.len(), 50);

    let cached_hit = get_leaderboards_snapshot_with(&proxy_only_cfg, Some(tmp.path()), 3600, false)
        .await
        .expect("cache hit");
    assert_eq!(cached_hit.origin, DataOrigin::DiskCache);
    assert!(!cached_hit.using_stale_cache);
}

#[tokio::test]
async fn proxy_invalid_schema_or_http_error_falls_back_to_direct_raw() {
    let proxy_srv = MockServer::start().await;
    let raw_srv = MockServer::start().await;

    // 代理返回 200 但结构非法（无 models 数组）以及 503 错误。
    Mock::given(method("GET"))
        .and(path_regex(r"unified_models\.json$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"error": "unavailable"})))
        .mount(&proxy_srv)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"manifest\.json$"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&proxy_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/unified_models.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_unified_json(12)))
        .expect(1)
        .mount(&raw_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_manifest_json("ok")))
        .expect(1)
        .mount(&raw_srv)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeaderboardEndpointConfig {
        proxy_prefix: Some(format!("{}/", proxy_srv.uri())),
        raw_base: raw_srv.uri(),
        timeout: Duration::from_secs(2),
    };

    let snap = get_leaderboards_snapshot_with(&cfg, Some(tmp.path()), 3600, true)
        .await
        .expect("direct fallback succeeds");
    assert_eq!(snap.origin, DataOrigin::RemoteDirect);
    assert_eq!(snap.top_models.len(), 12);
    assert!(snap.stale_sources.is_empty());
}

#[tokio::test]
async fn both_remote_failures_fall_back_to_stale_disk_cache_or_error_when_empty() {
    let down_srv = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&down_srv)
        .await;

    let tmp = tempfile::tempdir().unwrap();
    let bad_cfg = LeaderboardEndpointConfig {
        proxy_prefix: Some(format!("{}/", down_srv.uri())),
        raw_base: down_srv.uri(),
        timeout: Duration::from_secs(2),
    };

    // 无缓存时应报错。
    let err = get_leaderboards_snapshot_with(&bad_cfg, Some(tmp.path()), 3600, false)
        .await
        .expect_err("without cache must return error");
    assert!(err.msg.contains("503"));

    // 先写入一次合法缓存，再以 TTL=0 触发强刷失败 -> 应降级返回过期缓存。
    let ok_srv = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/unified_models.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_unified_json(8)))
        .mount(&ok_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/manifest.json"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&ok_srv)
        .await;

    let ok_cfg = LeaderboardEndpointConfig {
        proxy_prefix: None,
        raw_base: ok_srv.uri(),
        timeout: Duration::from_secs(2),
    };
    let fresh = get_leaderboards_snapshot_with(&ok_cfg, Some(tmp.path()), 3600, true)
        .await
        .expect("seed cache");
    assert_eq!(fresh.top_models.len(), 8);

    let degraded = get_leaderboards_snapshot_with(&bad_cfg, Some(tmp.path()), 0, false)
        .await
        .expect("stale cache fallback");
    assert_eq!(degraded.origin, DataOrigin::DiskCache);
    assert!(degraded.using_stale_cache);
    assert!(degraded.last_error.is_some());
    assert_eq!(degraded.top_models.len(), 8);
}
