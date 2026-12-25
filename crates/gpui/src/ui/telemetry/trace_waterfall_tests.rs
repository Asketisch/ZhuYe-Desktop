//! Trace 瀑布图归一化与视图切换单测。

use chrono::{TimeZone, Utc};
use zhuye_desktop_host::domain::insights::traces::TraceModelRef;
use zhuye_desktop_host::services::telemetry::TraceCall;
use zhuye_telemetry::UsageSnapshot;

use super::compute_call_waterfall;

fn sample_call(start_ms: i64, dur_ms: u64, tokens: u64, source: &str) -> TraceCall {
    TraceCall {
        started_at: Utc.timestamp_millis_opt(start_ms).unwrap(),
        completed_at: Utc.timestamp_millis_opt(start_ms + dur_ms as i64).unwrap(),
        duration_ms: dur_ms,
        attempt: 1,
        request_id: "r1".into(),
        trace_id: "t1".into(),
        turn_id: None,
        query_source: source.into(),
        model: TraceModelRef {
            model_id: "claude-test".into(),
            ..Default::default()
        },
        request: serde_json::Value::Null,
        response: serde_json::Value::Null,
        usage: UsageSnapshot {
            total_tokens: tokens,
            ..Default::default()
        },
    }
}

#[test]
fn waterfall_normalizes_and_marks_slowest() {
    let calls = vec![
        sample_call(1000, 200, 120, "main_turn"),
        sample_call(1200, 800, 500, "subagent"),
        sample_call(1500, 100, 80, "compact"),
    ];
    let (summary, bars) = compute_call_waterfall(&calls);
    assert_eq!(summary.total_calls, 3);
    assert_eq!(summary.total_duration_ms, 1100);
    assert_eq!(summary.span_window_ms, 1000);
    assert_eq!(summary.total_tokens, 700);
    assert_eq!(summary.slowest_index, Some(1));
    assert_eq!(bars.len(), 3);
    assert!(!bars[0].is_slowest);
    assert!(bars[1].is_slowest);
    assert!((bars[0].offset_ratio - 0.0).abs() < 1e-4);
    assert!((bars[1].offset_ratio - 0.2).abs() < 1e-4);
    assert!((bars[1].width_ratio - 0.8).abs() < 1e-4);
}

#[test]
fn waterfall_saturates_extreme_durations() {
    let mut c = sample_call(1000, 10, 5, "main_turn");
    c.duration_ms = u64::MAX;
    let mut c2 = sample_call(2000, 10, u64::MAX, "subagent");
    c2.duration_ms = 500;
    let (summary, bars) = compute_call_waterfall(&[c, c2]);
    assert_eq!(summary.total_duration_ms, u64::MAX);
    assert_eq!(summary.total_tokens, u64::MAX);
    assert!(summary.span_window_ms >= 1);
    assert!(
        bars.iter()
            .all(|b| b.offset_ratio.is_finite() && b.width_ratio.is_finite())
    );
}
