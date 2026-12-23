//! `PlanFailoverController` 单元测试：触发源收口（额度耗尽 / 配额轮询 / 错误判决）、
//! 目标选择严格按 `routing.main.fallbacks` 顺序、防抖与飞行锁、失效记忆剔除。
//! 时间一律显式传入，不依赖真实时钟。

use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::json;
use zhuye_config::ZhuyeConfig;
use zhuye_protocol::event_msg::{QuotaExhaustedEvent, RoutingEvent, RoutingEventKind};

use super::*;

const REFUSED: &str = "http: error sending request: connection refused";

fn after(base: Instant, secs: u64) -> Instant {
    base + Duration::from_secs(secs)
}

/// 三个都带 API key 与模型的模型组 `g1` / `g2` / `g3`，默认活跃 `g1`。
fn cfg_with(fallbacks: &[&str]) -> ZhuyeConfig {
    let mut text = String::new();
    for (id, key, model) in [
        ("g1", "sk-1", "m1"),
        ("g2", "sk-2", "m2"),
        ("g3", "sk-3", "m3"),
    ] {
        text.push_str(&format!(
            "[[model_group]]\nid = \"{id}\"\nendpoint = \"openai\"\napi_key = \"{key}\"\nmodel = \"{model}\"\n\n"
        ));
    }
    text.push_str("[active]\ngroup = \"g1\"\n");
    if !fallbacks.is_empty() {
        let list = fallbacks
            .iter()
            .map(|f| format!("\"{f}\""))
            .collect::<Vec<_>>()
            .join(", ");
        text.push_str(&format!("[routing.main]\nfallbacks = [{list}]\n"));
    }
    zhuye_config::load_from_str(&text).expect("config")
}

fn drained_ev(group: &str) -> RoutingEvent {
    RoutingEvent {
        kind: RoutingEventKind::GroupDrained,
        role: "main".into(),
        from_credential: Some(group.into()),
        to_credential: None,
        reason: "all_credentials_drained".into(),
        cooldown_until_ms: None,
    }
}

fn spec_fallback_ev(from: &str, to: &str) -> RoutingEvent {
    RoutingEvent {
        kind: RoutingEventKind::SpecFallback,
        role: "main".into(),
        from_credential: Some(format!("{from}/m")),
        to_credential: Some(format!("{to}/m")),
        reason: "retry_fallback".into(),
        cooldown_until_ms: None,
    }
}

fn quota_ev(provider: &str) -> QuotaExhaustedEvent {
    QuotaExhaustedEvent {
        provider: provider.into(),
        label: "k1".into(),
        used_tokens: 1000,
        max_tokens: 1000,
        window_ends_secs: 3600,
    }
}

/// 测试夹具：默认三个组全部启用、无组耗尽、自动切组开启。
struct Fixture {
    cfg: ZhuyeConfig,
    ctrl: PlanFailoverController,
    enabled: HashSet<String>,
    drained: HashSet<String>,
}

impl Fixture {
    fn new(fallbacks: &[&str]) -> Self {
        Self {
            cfg: cfg_with(fallbacks),
            ctrl: PlanFailoverController::new(),
            enabled: ["g1", "g2", "g3"].iter().map(|s| s.to_string()).collect(),
            drained: HashSet::new(),
        }
    }
}

#[test]
fn group_drained_switches_to_first_declared_fallback() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_routing_at(&drained_ev("g1"), &ctx, None, Instant::now());
    assert_eq!(
        out,
        FailoverOutcome::Switch(FailoverDecision {
            from_group: "g1".into(),
            to_group: "g2".into(),
            reason: "all_credentials_drained".into(),
        })
    );
}

#[test]
fn without_declared_fallbacks_reports_no_fallback_instead_of_blind_pick() {
    let mut f = Fixture::new(&[]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_routing_at(&drained_ev("g1"), &ctx, None, Instant::now());
    assert!(matches!(
        out,
        FailoverOutcome::NoFallback { ref from_group, .. } if from_group == "g1"
    ));
}

#[test]
fn fallback_order_skips_disabled_groups() {
    let mut f = Fixture::new(&["g2", "g3"]);
    f.enabled.remove("g2");
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_routing_at(&drained_ev("g1"), &ctx, None, Instant::now());
    assert!(matches!(
        out,
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g3"
    ));
}

#[test]
fn non_active_group_drained_is_ignored() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_routing_at(&drained_ev("g2"), &ctx, None, Instant::now());
    assert_eq!(out, FailoverOutcome::None);
}

#[test]
fn spec_fallback_is_temporary_and_never_persists_active_group() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_routing_at(&spec_fallback_ev("g1", "g2"), &ctx, None, Instant::now());
    assert_eq!(
        out,
        FailoverOutcome::TemporaryFallback {
            from_group: "g1".into(),
            to_group: "g2".into(),
            reason: "retry_fallback".into(),
        }
    );
}

#[test]
fn quota_exhausted_requires_verified_whole_group_drained() {
    let mut f = Fixture::new(&["g2"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    // 未经模型注册表复核：不切组。
    assert_eq!(
        f.ctrl
            .evaluate_quota_exhausted_at(&quota_ev("g1"), &ctx, Instant::now()),
        FailoverOutcome::None
    );
}

#[test]
fn quota_exhausted_switches_after_drained_verification() {
    let mut f = Fixture::new(&["g2"]);
    f.drained.insert("g1".into());
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let out = f
        .ctrl
        .evaluate_quota_exhausted_at(&quota_ev("g1"), &ctx, Instant::now());
    assert!(matches!(
        out,
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g2"
    ));
}

#[test]
fn transient_error_never_switches_group() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let details = json!({ "tried": [{ "label": "default", "outcome": "rate_limited" }] });
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: "all credentials exhausted (1 tried)",
        details: Some(&details),
    };
    assert_eq!(
        f.ctrl.evaluate_error_at(signal, None, &ctx, Instant::now()),
        FailoverOutcome::None
    );
}

#[test]
fn hard_exhaustion_and_outage_errors_switch_group() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let details = json!({ "tried": [{ "label": "default", "outcome": "quota_exhausted" }] });
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: "all credentials exhausted (1 tried)",
        details: Some(&details),
    };
    assert!(matches!(
        f.ctrl.evaluate_error_at(signal, None, &ctx, Instant::now()),
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g2"
    ));

    // 上游不可用同样切组（换夹具避免飞行锁影响）。
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let signal = ErrorSignal {
        code: "NETWORK_ERROR",
        message: REFUSED,
        details: None,
    };
    assert!(matches!(
        f.ctrl.evaluate_error_at(signal, None, &ctx, Instant::now()),
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g2"
    ));
}

#[test]
fn switch_is_debounced_until_commit_succeeds() {
    let t0 = Instant::now();
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    assert!(matches!(
        f.ctrl
            .evaluate_routing_at(&drained_ev("g1"), &ctx, None, t0),
        FailoverOutcome::Switch(_)
    ));
    // 飞行锁未释放时不重复触发。
    assert_eq!(
        f.ctrl
            .evaluate_routing_at(&drained_ev("g1"), &ctx, None, t0),
        FailoverOutcome::None
    );
    f.ctrl.record_switch_committed();
    // 落盘成功后 60s 防抖窗口内不再切组。
    assert_eq!(
        f.ctrl
            .evaluate_routing_at(&drained_ev("g1"), &ctx, None, after(t0, 5)),
        FailoverOutcome::None
    );
    assert!(matches!(
        f.ctrl
            .evaluate_routing_at(&drained_ev("g1"), &ctx, None, after(t0, 61)),
        FailoverOutcome::Switch(_)
    ));
}

#[test]
fn failed_switch_blacklists_target_group_briefly() {
    let t0 = Instant::now();
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    f.ctrl.record_switch_failed("g2");
    let out = f
        .ctrl
        .evaluate_routing_at(&drained_ev("g1"), &ctx, None, t0);
    assert!(matches!(
        out,
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g3"
    ));
}

#[test]
fn group_drained_respects_real_cooldown_reasons() {
    use zhuye_llm::CooldownReason;
    let t0 = Instant::now();
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    // 整组只是被 429 冷却：不切组。
    assert_eq!(
        f.ctrl.evaluate_routing_at(
            &drained_ev("g1"),
            &ctx,
            Some(&[CooldownReason::RateLimited {
                retry_after_ms: 60_000
            }]),
            t0
        ),
        FailoverOutcome::None
    );
    // 真实冷却原因变为额度耗尽：立即切组。
    assert!(matches!(
        f.ctrl.evaluate_routing_at(
            &drained_ev("g1"),
            &ctx,
            Some(&[CooldownReason::QuotaExhausted {
                window_ends_secs: 3600
            }]),
            after(t0, 10)
        ),
        FailoverOutcome::Switch(_)
    ));
}

#[test]
fn unset_active_group_resolves_real_group_and_avoids_self_switch() {
    let mut f = Fixture::new(&["g2", "g3"]);
    f.cfg.active.group = None;
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: true,
    };
    let signal = ErrorSignal {
        code: "NETWORK_ERROR",
        message: REFUSED,
        details: None,
    };
    // 未设 `[active].group` 时默认首组是 `g1`，故障后不得再选 `g1`。
    assert!(matches!(
        f.ctrl.evaluate_error_at(signal, None, &ctx, Instant::now()),
        FailoverOutcome::Switch(FailoverDecision { ref to_group, .. }) if to_group == "g2"
    ));
}

#[test]
fn disabled_auto_failover_blocks_every_path() {
    let mut f = Fixture::new(&["g2", "g3"]);
    let ctx = FailoverContext {
        cfg: &f.cfg,
        enabled_groups: &f.enabled,
        drained_groups: &f.drained,
        auto_failover: false,
    };
    let details = json!({ "tried": [{ "label": "default", "outcome": "quota_exhausted" }] });
    let signal = ErrorSignal {
        code: "ALL_CREDENTIALS_EXHAUSTED",
        message: "all credentials exhausted (1 tried)",
        details: Some(&details),
    };
    assert_eq!(
        f.ctrl.evaluate_error_at(signal, None, &ctx, Instant::now()),
        FailoverOutcome::None
    );
    assert_eq!(
        f.ctrl
            .evaluate_routing_at(&drained_ev("g1"), &ctx, None, Instant::now()),
        FailoverOutcome::None
    );
    assert_eq!(
        f.ctrl
            .evaluate_quota_exhausted_at(&quota_ev("g1"), &ctx, Instant::now()),
        FailoverOutcome::None
    );
}
