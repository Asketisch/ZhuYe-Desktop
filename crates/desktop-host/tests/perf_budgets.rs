//! 宿主机性能预算（冒烟级）—— 大数据量下的会话索引与回放墙钟上限。
//!
//! 阈值只防数量级回归（如会话索引被改成全量重扫、replay 退化为平方复杂度）；
//! 设 `PERF_STRICT=1` 时启用收紧后的本地预算。

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;
use tempfile::tempdir;
use zhuye_desktop_host::services::sessions::replay_session_at as replay_session;
use zhuye_protocol::ThreadId;
use zhuye_rollout::index as rollout_index;

fn strict() -> bool {
    std::env::var("PERF_STRICT").as_deref() == Ok("1")
}

fn uuid_v4(i: u32) -> String {
    format!("00000000-0000-4000-8000-{i:012x}")
}

fn seed_rollout_with_lines(base: &Path, id: &str, lines: usize, age_days: u64) {
    let now = chrono::Utc::now() - chrono::Duration::days(age_days as i64);
    let dir = base
        .join(now.format("%Y").to_string())
        .join(now.format("%m").to_string())
        .join(now.format("%d").to_string());
    std::fs::create_dir_all(&dir).expect("create rollout dir");
    let meta = json!({
        "type": "session_meta",
        "session_id": id,
        "model": "perf/model",
        "started_at": now.to_rfc3339(),
    });
    let mut body = format!("{meta}\n");
    for i in 0..lines {
        let record = json!({
            "type": "message",
            "turn_id": format!("00000000-0000-4000-8000-{:012x}", i / 2),
            "role": if i % 2 == 0 { "user" } else { "assistant" },
            "content": format!("性能预算探针记录 {id} #{i}:一段固定长度的测量文本。"),
        });
        body.push_str(&format!("{record}\n"));
    }
    std::fs::write(dir.join(format!("{id}.jsonl")), body).expect("write rollout file");
}

fn assert_within(name: &str, elapsed: Duration, loose: Duration, strict_budget: Duration) {
    let budget = if strict() { strict_budget } else { loose };
    assert!(
        elapsed < budget,
        "{name} 用了 {elapsed:?}（预算 {budget:?}，PERF_STRICT={}）：数量级回归",
        if strict() { "1" } else { "0" }
    );
}

#[test]
fn listing_500_sessions_stays_within_budget() {
    let dir = tempdir().expect("create tempdir");
    for i in 0..500 {
        seed_rollout_with_lines(dir.path(), &uuid_v4(i), 1, i as u64 % 30);
    }
    let t0 = Instant::now();
    let list = rollout_index::list_sessions(dir.path()).expect("list_sessions");
    let elapsed = t0.elapsed();
    assert!(
        list.len() >= 500,
        "应索引到 500 条会话，实际 {}",
        list.len()
    );
    assert_within(
        "list_sessions(500 条 rollout)",
        elapsed,
        Duration::from_secs(10),
        Duration::from_secs(3),
    );
}

#[tokio::test]
async fn replaying_a_5k_record_session_stays_within_budget() {
    let dir = tempdir().expect("create tempdir");
    let id_str = uuid_v4(0xF00);
    seed_rollout_with_lines(dir.path(), &id_str, 5_000, 1);
    let id = ThreadId::parse_str(&id_str).expect("valid ThreadId");
    let t0 = Instant::now();
    let records = replay_session(dir.path(), &id)
        .await
        .expect("replay_session");
    let elapsed = t0.elapsed();
    assert!(
        records.len() >= 5_000,
        "应回放 >= 5000 条记录，实际 {}",
        records.len()
    );
    assert_within(
        "replay_session(5k 条记录)",
        elapsed,
        Duration::from_secs(10),
        Duration::from_secs(3),
    );
}
