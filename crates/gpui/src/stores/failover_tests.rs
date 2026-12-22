//! `PlanFailoverController` 单元测试：三分判决（硬耗尽 / 上游不可用 / 临时冷却）、
//! `(0 tried)` 沿用判决、失效组剔除与记忆过期。时间一律显式传入，不依赖真实时钟。

use std::time::{Duration, Instant};

use serde_json::json;
use zhuye_config::ZhuyeConfig;
use zhuye_protocol::event_msg::{RoutingEvent, RoutingEventKind};

use super::*;

const MAX_ATTEMPTS: &str = "模型调用重试预算已耗尽(共尝试 11 次);请检查网络 / 端点可用性";
const BUDGET: &str = "模型调用重试总时长已超限(共尝试 3 次,耗时 120s);端点可能不可达或长时间无响应";
const REFUSED: &str = "http: error sending request: connection refused";
const HOST_DOWN: &str =
    "provider error: 502 Spark: dial tcp 192.168.50.73:8000: connect: host is down";

fn after(base: Instant, secs: u64) -> Instant {
    base + Duration::from_secs(secs)
}

fn drained(group: &str) -> RoutingEvent {
    RoutingEvent {
        kind: RoutingEventKind::GroupDrained,
        role: "main".into(),
        from_credential: Some(group.into()),
        to_credential: None,
        reason: "all_credentials_drained".into(),
        cooldown_until_ms: None,
    }
}

/// 测试夹具：三个都带 API key 的模型组 `a` / `b` / `c`（对应线上
/// `anthropic` / `openai` / `zhipu` 式布局），默认活跃 `c`。所有喂入均开启自动
/// Failover，返回切组目标（`None` = 不切组）。
struct Fixture {
    cfg: ZhuyeConfig,
    c: PlanFailoverController,
}

impl Fixture {
    fn new() -> Self {
        let cfg = zhuye_config::load_from_str(
            "[[model_group]]\nid = \"a\"\nendpoint = \"anthropic\"\napi_key = \"sk-a\"\nmodel = \"m-a\"\n\n\
             [[model_group]]\nid = \"b\"\nendpoint = \"openai\"\napi_key = \"sk-b\"\nmodel = \"m-b\"\n\n\
             [[model_group]]\nid = \"c\"\nendpoint = \"openai\"\napi_key = \"sk-c\"\nmodel = \"m-c\"\n\n\
             [active]\ngroup = \"c\"\n",
        )
        .unwrap();
        Self {
            cfg,
            c: PlanFailoverController::new(),
        }
    }

    fn active(&mut self, group: &str) {
        self.cfg.active.group = Some(group.to_string());
    }

    /// 喂入一条不带 details 的顶层错误。
    fn error(&mut self, now: Instant, code: &str, message: &str) -> Option<String> {
        let Self { cfg, c } = self;
        let signal = ErrorSignal {
            code,
            message,
            details: None,
        };
        c.evaluate_error_at(signal, None, cfg, true, now)
            .map(|d| d.to_group)
    }

    /// 以 `ALL_CREDENTIALS_EXHAUSTED` 喂入给定 `tried[].outcome`（空切片 = `(0 tried)`）。
    fn exhausted(&mut self, now: Instant, outcomes: &[&str]) -> Option<String> {
        let details = json!({
            "tried": outcomes
                .iter()
                .map(|o| json!({ "label": "default", "outcome": o }))
                .collect::<Vec<_>>(),
            "attempts": outcomes.len(),
        });
        let message = format!("all credentials exhausted ({} tried)", outcomes.len());
        let Self { cfg, c } = self;
        let signal = ErrorSignal {
            code: "ALL_CREDENTIALS_EXHAUSTED",
            message: &message,
            details: Some(&details),
        };
        c.evaluate_error_at(signal, None, cfg, true, now)
            .map(|d| d.to_group)
    }

    /// 喂入一条 `RoutingEvent`（可选注入组当前真实活跃冷却原因）。
    fn routing_with_cooldowns(
        &mut self,
        now: Instant,
        ev: &RoutingEvent,
        cooldowns: Option<&[zhuye_llm::CooldownReason]>,
    ) -> Option<String> {
        self.c
            .evaluate_routing_at(ev, &self.cfg, true, cooldowns, now)
            .map(|d| d.to_group)
    }

    /// 喂入一条无 registry 冷却快照的 `RoutingEvent`。
    fn routing(&mut self, now: Instant, ev: &RoutingEvent) -> Option<String> {
        self.routing_with_cooldowns(now, ev, None)
    }
}

/// 线上事故的最小复现：单凭据组一次 429 → 50s 后恢复目标被 `(0 tried)` 拒绝。
/// 修复前两步都会切组，把用户从只是临时冷却的 `c` 挪到别的组。
#[test]
fn rate_limit_cooldown_never_switches_groups() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["rate_limited"]), None, "临时冷却不该切组");
    assert_eq!(
        f.exhausted(after(t0, 50), &[]),
        None,
        "(0 tried) 沿用临时冷却判决"
    );
    assert_eq!(
        f.exhausted(after(t0, 120), &["overloaded"]),
        None,
        "overloaded 同属临时冷却"
    );
}

#[test]
fn zero_tried_without_prior_verdict_is_not_evidence() {
    assert_eq!(Fixture::new().exhausted(Instant::now(), &[]), None);
}

/// 真耗尽保持原有行为：立即切到下一个可用组（配置顺序优先），60s 防抖内不连切。
#[test]
fn quota_exhaustion_switches_to_next_usable_group() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["quota_exhausted"]), Some("a".into()));
    assert_eq!(f.exhausted(t0, &["auth"]), None, "防抖内不连切");
    assert_eq!(f.exhausted(after(t0, 61), &["auth"]), Some("a".into()));
}

/// 真耗尽过一次的组，随后的 `(0 tried)` 仍按硬耗尽处理（凭据还在长冷却中）。
#[test]
fn zero_tried_after_hard_verdict_still_switches() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["quota_exhausted"]), Some("a".into()));
    // 用户手动切回 `c` 后再次被长冷却拒绝：沿用硬耗尽判决。
    assert_eq!(f.exhausted(after(t0, 61), &[]), Some("a".into()));
}

/// 上游宕机：切组并记住失效组；其余候选也失效时原地不动，不弹回死组。
#[test]
fn outage_switches_and_remembers_dead_groups() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    f.active("a");
    assert_eq!(
        f.error(t0, "MAX_ATTEMPTS", MAX_ATTEMPTS),
        Some("b".into()),
        "a 上游不可用 → 切到 b"
    );
    f.active("b");
    assert_eq!(
        f.error(after(t0, 61), "NETWORK_ERROR", REFUSED),
        Some("c".into()),
        "b 也不可用 → 切到 c"
    );
    // c 真耗尽：a / b 都在失效记忆期内，宁可原地报错也不弹回死组。
    f.active("c");
    assert_eq!(f.exhausted(after(t0, 122), &["quota_exhausted"]), None);
}

#[test]
fn all_groups_down_stays_on_last_group() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    f.active("a");
    assert_eq!(
        f.error(t0, "RETRY_BUDGET_EXHAUSTED", BUDGET),
        Some("b".into())
    );
    f.active("b");
    assert_eq!(
        f.error(after(t0, 61), "RETRY_BUDGET_EXHAUSTED", BUDGET),
        Some("c".into())
    );
    f.active("c");
    assert_eq!(
        f.error(after(t0, 122), "RETRY_BUDGET_EXHAUSTED", BUDGET),
        None,
        "全部候选都失效 → 原地不动"
    );
}

/// 失效记忆 10 分钟后过期：恢复的组重新成为候选（如断网恢复后的原组）。
#[test]
fn outage_memory_expires() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    f.active("a");
    assert_eq!(f.error(t0, "NETWORK_ERROR", REFUSED), Some("b".into()));
    f.active("c");
    assert_eq!(
        f.exhausted(after(t0, 601), &["quota_exhausted"]),
        Some("a".into()),
        "a 的失效判决已过期"
    );
}

#[test]
fn provider_error_5xx_is_outage_but_4xx_is_not() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(
        f.error(t0, "PROVIDER_ERROR", HOST_DOWN),
        Some("a".into()),
        "5xx = 上游不可用"
    );
    assert_eq!(
        f.error(t0, "PROVIDER_ERROR", "provider error: 404 model not found"),
        None,
        "4xx 是请求级错误"
    );
}

#[test]
fn exhaustion_wordlist_and_auth_exclusion_are_preserved() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    let wordlist = "provider error: 402 {\"error\":{\"code\":\"insufficient_balance\"}}";
    assert_eq!(
        f.error(t0, "PROVIDER_ERROR", wordlist),
        Some("a".into()),
        "耗尽词表命中 → 仍按硬耗尽切组"
    );
    assert_eq!(
        f.error(t0, "PROVIDER_ERROR", "provider error: 401 invalid api key"),
        None,
        "401 不切组，不掩盖密钥无效"
    );
    assert_eq!(f.error(t0, "AUTH_FAILED", "auth failed"), None);
}

/// 顶层限流 / 过载错误与请求级失败都不构成切组证据。
#[test]
fn transient_and_request_level_errors_do_not_switch() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    let goal = "Goal 自动校验失败，已停止自动续跑: LLM error during verification: rate limited, retry after 1000ms";
    assert_eq!(
        f.error(t0, "RATE_LIMITED", "rate limited, retry after 1000ms"),
        None
    );
    assert_eq!(
        f.error(t0, "OVERLOADED", "provider overloaded, retry after 2000ms"),
        None
    );
    assert_eq!(f.error(t0, "GOAL_VERIFY_FAILED", goal), None);
    for outcome in ["context_too_long", "invalid_request", "provider_4xx"] {
        assert_eq!(f.exhausted(t0, &[outcome]), None, "{outcome} 不该切组");
    }
}

/// 多凭据混合结果取最严重的一类。
#[test]
fn mixed_outcomes_take_the_most_severe_verdict() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(
        f.exhausted(t0, &["rate_limited", "quota_exhausted"]),
        Some("a".into())
    );
    assert_eq!(
        f.exhausted(t0, &["rate_limited", "provider_5xx"]),
        None,
        "防抖内"
    );
    assert_eq!(
        f.exhausted(after(t0, 61), &["rate_limited", "provider_5xx"]),
        Some("a".into())
    );
}

#[test]
fn disabled_flag_disables_every_path() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    let details = json!({ "tried": [{ "label": "default", "outcome": "quota_exhausted" }] });
    let exhausted = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: "all credentials exhausted (1 tried)",
        details: Some(&details),
    };
    let drained = drained("c");
    let (cfg, c) = (&f.cfg, &mut f.c);
    assert!(
        c.evaluate_error_at(exhausted, None, cfg, false, t0)
            .is_none()
    );
    assert!(
        c.evaluate_routing_at(&drained, cfg, false, None, t0)
            .is_none()
    );
}

/// `(0 tried)` 不得刷新旧判决时间戳：超过 TTL 后记忆必须自然过期。
#[test]
fn zero_tried_does_not_refresh_verdict_ttl() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["quota_exhausted"]), Some("a".into()));
    // 55 分钟后触发 `(0 tried)`：仍在 1h TTL 内，沿用 Hard 并切组。
    assert_eq!(f.exhausted(after(t0, 55 * 60), &[]), Some("a".into()));
    // 到 61 分钟（自首次 Hard 起已过期）：若被误续期则仍会切组，正确行为是返回 None。
    assert_eq!(f.exhausted(after(t0, 61 * 60), &[]), None);
}

/// 瞬态冷却不得覆盖仍在记忆期内的硬耗尽判决。
#[test]
fn transient_does_not_overwrite_active_hard_verdict() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["quota_exhausted"]), Some("a".into()));
    assert_eq!(f.exhausted(after(t0, 10), &["rate_limited"]), None);
    // `(0 tried)` 与 `GroupDrained` 仍应按 Hard 处理。
    assert_eq!(f.exhausted(after(t0, 61), &[]), Some("a".into()));
}

/// `GroupDrained` 优先采信真实冷却原因：纯限流不误切，真耗尽不被旧 `Transient` 吞掉。
#[test]
fn group_drained_uses_real_cooldown_reasons() {
    use zhuye_llm::CooldownReason;
    let mut f = Fixture::new();
    let t0 = Instant::now();
    // 先到 `GroupDrained`（此前无 `ALL_CREDENTIALS_EXHAUSTED` 记录），但冷却原因仅为 429 → 不切。
    assert_eq!(
        f.routing_with_cooldowns(
            t0,
            &drained("c"),
            Some(&[CooldownReason::RateLimited {
                retry_after_ms: 60_000
            }])
        ),
        None
    );
    // 即使 `c` 刚吃过 429 记下了 Transient，只要真实冷却已变成 QuotaExhausted → 立即切。
    assert_eq!(f.exhausted(after(t0, 5), &["rate_limited"]), None);
    assert_eq!(
        f.routing_with_cooldowns(
            after(t0, 10),
            &drained("c"),
            Some(&[CooldownReason::QuotaExhausted {
                window_ends_secs: 3600
            }])
        ),
        Some("a".into())
    );
}

/// 单凭据 429 也会经 `OnModelPoolExhausted` 发出 `SpecFallback`：临时冷却期不得持久化切组。
#[test]
fn spec_fallback_respects_transient_verdict() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["rate_limited"]), None);
    let ev = RoutingEvent {
        kind: RoutingEventKind::SpecFallback,
        role: "main".into(),
        from_credential: Some("c/m-c".into()),
        to_credential: Some("a/m-a".into()),
        reason: "all_credentials_exhausted".into(),
        cooldown_until_ms: None,
    };
    assert_eq!(f.routing(after(t0, 5), &ev), None);
}

/// 顶层错误分类收口：5xx 带计费词仍按 Outage、`INVALID_REQUEST` 负向词否决、`GOAL_*` 不切主组、
/// 消息中的 `40123` 不被误当成 401 排除。
#[test]
fn top_level_error_classification_avoids_false_positives() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    // 限流负向词否决模糊词（同上游 `exhaustion.rs` 用例）。
    assert_eq!(
        f.error(
            t0,
            "INVALID_REQUEST",
            "invalid request: too many requests, quota parameter invalid"
        ),
        None
    );
    // Goal 校验模型可能与主组不同，其文案含耗尽词也不得切主组。
    assert_eq!(
        f.error(
            t0,
            "GOAL_VERIFY_FAILED",
            "Goal 自动校验失败，已停止自动续跑: insufficient_quota"
        ),
        None
    );
    // 5xx 含「余额不足」仍按 Outage（10m 记忆），而非 Hard（1h）。
    assert_eq!(
        f.error(t0, "PROVIDER_ERROR", "provider error: 500 余额不足"),
        Some("a".into())
    );
    f.active("a");
    assert_eq!(
        f.error(
            after(t0, 61),
            "PROVIDER_ERROR",
            "provider error: 502 request 40123 failed"
        ),
        Some("b".into()),
        "502 消息中的 request 40123 不得被误判为 401"
    );
    // 记忆期内 a/c 均不可用，b 耗尽返回 None；10m 后 c 的 Outage 过期（若误判 Hard 则仍不可用）。
    f.active("b");
    assert_eq!(f.exhausted(after(t0, 122), &["quota_exhausted"]), None);
    assert_eq!(
        f.exhausted(after(t0, 601), &["quota_exhausted"]),
        Some("c".into()),
        "500 余额不足应按 10m Outage 过期而非 1h Hard"
    );
}

/// `[active].group` 未显式设置时，必须回退解析实际活跃组，避免把判决写到 `""` 并切回自身。
#[test]
fn unset_active_group_resolves_real_group_and_avoids_self_switch() {
    let mut f = Fixture::new();
    f.cfg.active.group = None;
    let t0 = Instant::now();
    // 未设 `[active].group` 时默认首组是 `a`，故障后不得再选 `a`。
    assert_eq!(f.error(t0, "NETWORK_ERROR", REFUSED), Some("b".into()));
}

/// 路由事件：已知临时冷却的「耗尽」不切；切组时跳过失效组。
#[test]
fn routing_events_respect_verdict_memory() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    assert_eq!(f.exhausted(t0, &["rate_limited"]), None);
    assert_eq!(
        f.routing(after(t0, 5), &drained("c")),
        None,
        "c 的耗尽是临时冷却"
    );
    f.active("a");
    assert_eq!(
        f.error(after(t0, 61), "NETWORK_ERROR", REFUSED),
        Some("b".into())
    );
    assert_eq!(
        f.routing(after(t0, 122), &drained("b")),
        Some("c".into()),
        "a 已失效，b 耗尽后跳到 c"
    );
}

/// `SpecFallback` 指向失效组时不落进去，改选下一个可用组。
#[test]
fn spec_fallback_skips_dead_target() {
    let mut f = Fixture::new();
    let t0 = Instant::now();
    f.active("a");
    assert_eq!(f.error(t0, "NETWORK_ERROR", REFUSED), Some("b".into()));
    // 引擎在活跃组 `b` 上路由到备选 `a`：a 已知失效，不该把活跃组持久化切过去。
    f.active("b");
    let ev = RoutingEvent {
        kind: RoutingEventKind::SpecFallback,
        role: "main".into(),
        from_credential: Some("b/m-b".into()),
        to_credential: Some("a/m-a".into()),
        reason: "quota_exhausted".into(),
        cooldown_until_ms: None,
    };
    assert_eq!(
        f.routing(after(t0, 61), &ev),
        Some("c".into()),
        "a 已失效 → 改选 c"
    );
}
