//! `VerdictMemory` 单元测试：三分判决（硬耗尽 / 上游不可用 / 临时冷却）、
//! `(0 tried)` 沿用判决、失效记忆过期与瞬态不覆盖硬耗尽。时间一律显式传入，不依赖真实时钟。

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;

const MAX_ATTEMPTS: &str = "模型调用重试预算已耗尽(共尝试 11 次);请检查网络 / 端点可用性";
const REFUSED: &str = "http: error sending request: connection refused";
const HOST_DOWN: &str =
    "provider error: 502 Spark: dial tcp 192.168.50.73:8000: connect: host is down";

fn after(base: Instant, secs: u64) -> Instant {
    base + Duration::from_secs(secs)
}

fn plain<'a>(code: &'a str, message: &'a str) -> ErrorSignal<'a> {
    ErrorSignal {
        code,
        message,
        details: None,
    }
}

fn exhausted(outcomes: &[&str]) -> (String, Value) {
    let details = json!({
        "tried": outcomes
            .iter()
            .map(|o| json!({ "label": "default", "outcome": o }))
            .collect::<Vec<_>>(),
        "attempts": outcomes.len(),
    });
    (
        format!("all credentials exhausted ({} tried)", outcomes.len()),
        details,
    )
}

#[test]
fn hard_outcomes_are_exhaustion_verdicts() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    for outcome in ["quota_exhausted", "auth"] {
        let (message, details) = exhausted(&[outcome]);
        let signal = ErrorSignal {
            code: "ALL_CREDENTIALS_EXHAUSTED",
            message: &message,
            details: Some(&details),
        };
        assert_eq!(mem.judge(signal, "g1", now), Some(Verdict::Hard));
    }
}

#[test]
fn outage_and_transient_outcomes_are_distinguished() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    for outcome in [
        "provider_5xx",
        "network",
        "max_attempts",
        "retry_budget_exhausted",
    ] {
        let (message, details) = exhausted(&[outcome]);
        let signal = ErrorSignal {
            code: "ALL_CREDENTIALS_EXHAUSTED",
            message: &message,
            details: Some(&details),
        };
        assert_eq!(mem.judge(signal, "g1", now), Some(Verdict::Outage));
    }
    for outcome in ["rate_limited", "overloaded"] {
        let (message, details) = exhausted(&[outcome]);
        let signal = ErrorSignal {
            code: "ALL_CREDENTIALS_EXHAUSTED",
            message: &message,
            details: Some(&details),
        };
        assert_eq!(mem.judge(signal, "g1", now), Some(Verdict::Transient));
    }
}

#[test]
fn mixed_outcomes_take_the_most_severe_verdict() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    let (message, details) = exhausted(&["rate_limited", "quota_exhausted"]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(mem.judge(signal, "g1", now), Some(Verdict::Hard));
}

#[test]
fn zero_tried_reuses_verdict_without_refreshing_ttl() {
    let mut mem = VerdictMemory::default();
    let t0 = Instant::now();
    let (message, details) = exhausted(&["quota_exhausted"]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(mem.judge(signal, "g1", t0), Some(Verdict::Hard));
    // 55 分钟后触发 `(0 tried)`：仍在 1h TTL 内，沿用 Hard。
    let (message, details) = exhausted(&[]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(
        mem.judge(signal, "g1", after(t0, 55 * 60)),
        Some(Verdict::Hard)
    );
    // 到 61 分钟（自首次 Hard 起已过期）：`(0 tried)` 不得续期。
    assert_eq!(mem.judge(signal, "g1", after(t0, 61 * 60)), None);
}

#[test]
fn zero_tried_without_prior_verdict_is_not_evidence() {
    let mut mem = VerdictMemory::default();
    let (message, details) = exhausted(&[]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(mem.judge(signal, "g1", Instant::now()), None);
}

#[test]
fn transient_does_not_overwrite_active_hard_verdict() {
    let mut mem = VerdictMemory::default();
    let t0 = Instant::now();
    let (message, details) = exhausted(&["quota_exhausted"]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(mem.judge(signal, "g1", t0), Some(Verdict::Hard));
    let (message, details) = exhausted(&["rate_limited"]);
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: &message,
        details: Some(&details),
    };
    assert_eq!(mem.judge(signal, "g1", after(t0, 10)), Some(Verdict::Hard));
}

#[test]
fn provider_error_5xx_is_outage_but_4xx_is_not() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    assert_eq!(
        mem.judge(plain("PROVIDER_ERROR", HOST_DOWN), "g1", now),
        Some(Verdict::Outage)
    );
    assert_eq!(
        mem.judge(
            plain("PROVIDER_ERROR", "provider error: 404 model not found"),
            "g1",
            now
        ),
        None
    );
}

#[test]
fn exhaustion_wordlist_and_auth_exclusion_are_preserved() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    let wordlist = "provider error: 402 {\"error\":{\"code\":\"insufficient_balance\"}}";
    assert_eq!(
        mem.judge(plain("PROVIDER_ERROR", wordlist), "g1", now),
        Some(Verdict::Hard)
    );
    assert_eq!(
        mem.judge(
            plain("PROVIDER_ERROR", "provider error: 401 invalid api key"),
            "g1",
            now
        ),
        None
    );
    assert_eq!(
        mem.judge(plain("AUTH_FAILED", "auth failed"), "g1", now),
        None
    );
}

#[test]
fn transient_and_request_level_errors_are_not_verdicts() {
    let mut mem = VerdictMemory::default();
    let now = Instant::now();
    let goal = "Goal 自动校验失败，已停止自动续跑: LLM error during verification: rate limited, retry after 1000ms";
    assert_eq!(
        mem.judge(
            plain("RATE_LIMITED", "rate limited, retry after 1000ms"),
            "g1",
            now
        ),
        None
    );
    assert_eq!(
        mem.judge(
            plain("OVERLOADED", "provider overloaded, retry after 2000ms"),
            "g1",
            now
        ),
        None
    );
    assert_eq!(
        mem.judge(plain("GOAL_VERIFY_FAILED", goal), "g1", now),
        None
    );
    for outcome in ["context_too_long", "invalid_request", "provider_4xx"] {
        let (message, details) = exhausted(&[outcome]);
        let signal = ErrorSignal {
            code: "ALL_CREDENTIALS_EXHAUSTED",
            message: &message,
            details: Some(&details),
        };
        assert_eq!(mem.judge(signal, "g1", now), None, "{outcome} 不该判决");
    }
}

#[test]
fn top_level_error_classification_avoids_false_positives() {
    let mut mem = VerdictMemory::default();
    let t0 = Instant::now();
    // 限流负向词否决模糊词（同上游 `exhaustion.rs` 用例）。
    assert_eq!(
        mem.judge(
            plain(
                "INVALID_REQUEST",
                "invalid request: too many requests, quota parameter invalid"
            ),
            "g1",
            t0
        ),
        None
    );
    // Goal 校验模型可能与主组不同，其文案含耗尽词也不得判决主组。
    assert_eq!(
        mem.judge(
            plain(
                "GOAL_VERIFY_FAILED",
                "Goal 自动校验失败，已停止自动续跑: insufficient_quota"
            ),
            "g1",
            t0
        ),
        None
    );
    // 5xx 含「余额不足」仍按 Outage（10m 记忆），而非 Hard（1h）。
    assert_eq!(
        mem.judge(
            plain("PROVIDER_ERROR", "provider error: 500 余额不足"),
            "g1",
            t0
        ),
        Some(Verdict::Outage)
    );
    // 消息中的 request 40123 不得被误判为 401 排除。
    assert_eq!(
        mem.judge(
            plain("PROVIDER_ERROR", "provider error: 502 request 40123 failed"),
            "g1",
            after(t0, 61)
        ),
        Some(Verdict::Outage)
    );
    // 顶层网络 / 重试预算错误按 Outage。
    assert_eq!(
        mem.judge(plain("MAX_ATTEMPTS", MAX_ATTEMPTS), "g1", t0),
        Some(Verdict::Outage)
    );
    assert_eq!(
        mem.judge(plain("NETWORK_ERROR", REFUSED), "g1", t0),
        Some(Verdict::Outage)
    );
}

#[test]
fn avoided_groups_expire_with_their_verdict_ttl() {
    let mut mem = VerdictMemory::default();
    let t0 = Instant::now();
    assert_eq!(
        mem.judge(plain("NETWORK_ERROR", REFUSED), "g1", t0),
        Some(Verdict::Outage)
    );
    assert!(mem.is_avoided("g1", after(t0, 60)));
    // 10 分钟后 Outage 记忆过期：恢复的组重新成为候选。
    assert!(!mem.is_avoided("g1", after(t0, 601)));
}
