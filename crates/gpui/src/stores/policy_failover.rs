//! 严格版跨模型组 Failover 决策器（从 `policy.rs` 拆出，守住 ≤ 500 行预算）。
//!
//! 关键约束：
//! - 严格遵循 `[routing.main].fallbacks` 声明顺序，绝不盲选无关模型组；
//! - 跳过未声明、已在侧车目录禁用、整组凭据冷却、近期切换失败、无凭据或无可用模型的组；
//! - 仅对当前活跃组（`cfg.active.group`）的 `GroupDrained` 或经 `model_registry` 验证整组耗尽的
//!   `QuotaExhausted` 执行持久化切组；
//! - `SpecFallback` 仅作单次请求临时提示，绝不篡改 `[active].group`；
//! - 60s 防抖窗口仅在异步切组真正落盘成功后由 [`PlanFailoverController::record_switch_committed`] 提交。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_protocol::event_msg::{QuotaExhaustedEvent, RoutingEvent, RoutingEventKind};

const FAILOVER_DEBOUNCE: Duration = Duration::from_secs(60);
const FAILED_GROUP_COOLDOWN: Duration = Duration::from_secs(60);
const NO_FALLBACK_NOTIFY_DEBOUNCE: Duration = Duration::from_secs(60);

/// 额度耗尽与跨组自动切换候选决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailoverDecision {
    pub from_group: String,
    pub to_group: String,
    pub reason: String,
}

/// Failover 评估结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailoverOutcome {
    /// 无需动作。
    None,
    /// 需要持久化切换 `[active].group`。
    Switch(FailoverDecision),
    /// 仅单次请求回退（`SpecFallback`），只展示临时提示，不修改 `[active].group`。
    TemporaryFallback {
        from_group: String,
        to_group: String,
        reason: String,
    },
    /// 当前活跃组已整组耗尽，但未配置或无可用的 `routing.main.fallbacks`。
    NoFallback { from_group: String, reason: String },
}

#[derive(Debug, Default)]
pub struct PlanFailoverController {
    last_switch_at: Option<Instant>,
    in_flight_target: Option<String>,
    recently_failed_groups: HashMap<String, Instant>,
    last_no_fallback: Option<(String, Instant)>,
}

impl PlanFailoverController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 评估 `Routing(GroupDrained | SpecFallback)` 事件。
    pub fn evaluate_routing(
        &mut self,
        ev: &RoutingEvent,
        cfg: &ZhuyeConfig,
        enabled_groups: &HashSet<String>,
        drained_groups: &HashSet<String>,
        auto_failover: bool,
    ) -> FailoverOutcome {
        match ev.kind {
            RoutingEventKind::GroupDrained => {
                if !auto_failover {
                    return FailoverOutcome::None;
                }
                let drained = ev.from_credential.as_deref().unwrap_or("").trim();
                let active = cfg.active.group.as_deref().unwrap_or("").trim();
                if active.is_empty() || drained != active {
                    return FailoverOutcome::None;
                }
                self.evaluate_active_drained(
                    active,
                    &ev.reason,
                    cfg,
                    enabled_groups,
                    drained_groups,
                )
            }
            RoutingEventKind::SpecFallback => {
                let from_group = cfg.active.group.as_deref().unwrap_or("").trim();
                let target_spec = ev.to_credential.as_deref().unwrap_or("").trim();
                let to_group = target_spec.split('/').next().unwrap_or("").trim();
                if to_group.is_empty() || to_group == from_group {
                    return FailoverOutcome::None;
                }
                FailoverOutcome::TemporaryFallback {
                    from_group: from_group.to_string(),
                    to_group: to_group.to_string(),
                    reason: ev.reason.clone(),
                }
            }
            _ => FailoverOutcome::None,
        }
    }

    /// 评估 `QuotaExhausted` 事件：仅当命中当前活跃组且经 `model_registry` 证实整组耗尽时才触发。
    pub fn evaluate_quota_exhausted(
        &mut self,
        ev: &QuotaExhaustedEvent,
        cfg: &ZhuyeConfig,
        enabled_groups: &HashSet<String>,
        drained_groups: &HashSet<String>,
        auto_failover: bool,
    ) -> FailoverOutcome {
        if !auto_failover {
            return FailoverOutcome::None;
        }
        let active = cfg.active.group.as_deref().unwrap_or("").trim();
        if active.is_empty() || ev.provider.trim() != active {
            return FailoverOutcome::None;
        }
        if !drained_groups.contains(active) {
            return FailoverOutcome::None;
        }
        let reason = format!("quota_exhausted:{}/{}", ev.provider, ev.label);
        self.evaluate_active_drained(active, &reason, cfg, enabled_groups, drained_groups)
    }

    /// 异步 `switch_active_group` 落盘成功后调用，正式开启 60s 防抖窗口。
    pub fn record_switch_committed(&mut self) {
        self.in_flight_target = None;
        self.last_switch_at = Some(Instant::now());
    }

    /// 异步 `switch_active_group` 失败时调用：释放飞行锁并短暂拉黑目标组以防反复震荡。
    pub fn record_switch_failed(&mut self, to_group: &str) {
        self.in_flight_target = None;
        let gid = to_group.trim();
        if !gid.is_empty() {
            self.recently_failed_groups
                .insert(gid.to_string(), Instant::now());
        }
    }

    fn evaluate_active_drained(
        &mut self,
        active_group: &str,
        reason: &str,
        cfg: &ZhuyeConfig,
        enabled_groups: &HashSet<String>,
        drained_groups: &HashSet<String>,
    ) -> FailoverOutcome {
        let now = Instant::now();
        self.prune_failed_groups(now);
        if self.in_flight_target.is_some() {
            return FailoverOutcome::None;
        }
        if let Some(prev) = self.last_switch_at
            && now.duration_since(prev) < FAILOVER_DEBOUNCE
        {
            return FailoverOutcome::None;
        }
        if let Some(target) = pick_fallback_group(
            cfg,
            active_group,
            enabled_groups,
            drained_groups,
            &self.recently_failed_groups,
            now,
        ) {
            self.in_flight_target = Some(target.clone());
            return FailoverOutcome::Switch(FailoverDecision {
                from_group: active_group.to_string(),
                to_group: target,
                reason: reason.to_string(),
            });
        }
        if let Some((prev_group, prev_at)) = &self.last_no_fallback
            && prev_group == active_group
            && now.duration_since(*prev_at) < NO_FALLBACK_NOTIFY_DEBOUNCE
        {
            return FailoverOutcome::None;
        }
        self.last_no_fallback = Some((active_group.to_string(), now));
        FailoverOutcome::NoFallback {
            from_group: active_group.to_string(),
            reason: reason.to_string(),
        }
    }

    fn prune_failed_groups(&mut self, now: Instant) {
        self.recently_failed_groups
            .retain(|_, at| now.duration_since(*at) < FAILED_GROUP_COOLDOWN);
    }
}

fn pick_fallback_group(
    cfg: &ZhuyeConfig,
    from_group: &str,
    enabled_groups: &HashSet<String>,
    drained_groups: &HashSet<String>,
    recently_failed: &HashMap<String, Instant>,
    now: Instant,
) -> Option<String> {
    let fallbacks = cfg.routing.as_ref()?.main.fallbacks.as_slice();
    for raw in fallbacks {
        let gid = raw.trim().split('/').next().unwrap_or("").trim();
        if gid.is_empty() || gid == from_group {
            continue;
        }
        let Some(group) = cfg.model_group.iter().find(|g| g.id.trim() == gid) else {
            continue;
        };
        if is_group_usable(group, enabled_groups, drained_groups, recently_failed, now) {
            return Some(gid.to_string());
        }
    }
    None
}

fn is_group_usable(
    group: &ModelGroupSection,
    enabled_groups: &HashSet<String>,
    drained_groups: &HashSet<String>,
    recently_failed: &HashMap<String, Instant>,
    now: Instant,
) -> bool {
    let gid = group.id.trim();
    if gid.is_empty() || !enabled_groups.contains(gid) || drained_groups.contains(gid) {
        return false;
    }
    if recently_failed
        .get(gid)
        .is_some_and(|at| now.duration_since(*at) < FAILED_GROUP_COOLDOWN)
    {
        return false;
    }
    let has_credential = !group.api_key.as_deref().unwrap_or("").trim().is_empty()
        || group
            .credentials
            .iter()
            .any(|c| !c.api_key.trim().is_empty())
        || group.endpoint == "ollama";
    let has_model = group.model.as_deref().is_some_and(|m| !m.trim().is_empty())
        || group
            .credentials
            .iter()
            .any(|c| c.model.as_deref().is_some_and(|m| !m.trim().is_empty()));
    has_credential && has_model
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_config::schema::{CredentialConfig, RoutingSection, SpecSlotConfig};

    fn group(id: &str, key: &str, model: &str) -> ModelGroupSection {
        ModelGroupSection {
            id: id.into(),
            endpoint: "openai".into(),
            api_key: Some(key.into()),
            model: (!model.is_empty()).then(|| model.into()),
            ..Default::default()
        }
    }

    fn base_cfg(fallbacks: Vec<&str>) -> ZhuyeConfig {
        let mut cfg = ZhuyeConfig::default();
        cfg.active.group = Some("g1".into());
        cfg.model_group = vec![
            group("g1", "sk-1", "m1"),
            group("g2", "sk-2", "m2"),
            group("g3", "sk-3", "m3"),
        ];
        if !fallbacks.is_empty() {
            cfg.routing = Some(RoutingSection {
                main: SpecSlotConfig {
                    fallbacks: fallbacks.into_iter().map(str::to_string).collect(),
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        cfg
    }

    fn enabled(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn drained_ev(group_id: &str) -> RoutingEvent {
        RoutingEvent {
            kind: RoutingEventKind::GroupDrained,
            role: "main".into(),
            from_credential: Some(group_id.into()),
            to_credential: None,
            reason: "all_credentials_drained".into(),
            cooldown_until_ms: None,
        }
    }

    #[test]
    fn never_blind_picks_when_no_fallbacks_configured() {
        let mut ctrl = PlanFailoverController::new();
        let cfg = base_cfg(vec![]);
        let out = ctrl.evaluate_routing(
            &drained_ev("g1"),
            &cfg,
            &enabled(&["g1", "g2", "g3"]),
            &HashSet::new(),
            true,
        );
        assert!(
            matches!(out, FailoverOutcome::NoFallback { ref from_group, .. } if from_group == "g1")
        );
    }

    #[test]
    fn follows_fallbacks_order_and_skips_disabled_drained_and_model_less() {
        let mut ctrl = PlanFailoverController::new();
        let mut cfg = base_cfg(vec!["g2/m2", "g4", "g3"]);
        cfg.model_group.push(ModelGroupSection {
            id: "g4".into(),
            endpoint: "openai".into(),
            credentials: vec![CredentialConfig {
                label: "k".into(),
                api_key: "sk-4".into(),
                model: None,
                ..Default::default()
            }],
            model: None,
            ..Default::default()
        });
        // g2 被禁用，g4 缺模型，应按序选中 g3
        let out = ctrl.evaluate_routing(
            &drained_ev("g1"),
            &cfg,
            &enabled(&["g1", "g3", "g4"]),
            &HashSet::new(),
            true,
        );
        assert_eq!(
            out,
            FailoverOutcome::Switch(FailoverDecision {
                from_group: "g1".into(),
                to_group: "g3".into(),
                reason: "all_credentials_drained".into(),
            })
        );

        // 模拟落盘失败释放飞行锁并短时拉黑 g3，再触发时无可用备用组
        ctrl.record_switch_failed("g3");
        let out_after_fail = ctrl.evaluate_routing(
            &drained_ev("g1"),
            &cfg,
            &enabled(&["g1", "g3"]),
            &HashSet::new(),
            true,
        );
        assert!(matches!(out_after_fail, FailoverOutcome::NoFallback { .. }));
    }

    #[test]
    fn ignores_non_active_group_drained_and_does_not_persist_spec_fallback() {
        let mut ctrl = PlanFailoverController::new();
        let cfg = base_cfg(vec!["g2", "g3"]);
        let en = enabled(&["g1", "g2", "g3"]);

        assert_eq!(
            ctrl.evaluate_routing(&drained_ev("g2"), &cfg, &en, &HashSet::new(), true),
            FailoverOutcome::None
        );

        let spec_fb = RoutingEvent {
            kind: RoutingEventKind::SpecFallback,
            role: "main".into(),
            from_credential: Some("g1/m1".into()),
            to_credential: Some("g2/m2".into()),
            reason: "retry_fallback".into(),
            cooldown_until_ms: None,
        };
        assert_eq!(
            ctrl.evaluate_routing(&spec_fb, &cfg, &en, &HashSet::new(), true),
            FailoverOutcome::TemporaryFallback {
                from_group: "g1".into(),
                to_group: "g2".into(),
                reason: "retry_fallback".into(),
            }
        );
    }

    #[test]
    fn quota_exhausted_requires_verified_whole_group_drained_and_debounce_waits_for_commit() {
        let mut ctrl = PlanFailoverController::new();
        let cfg = base_cfg(vec!["g2"]);
        let en = enabled(&["g1", "g2"]);
        let q = QuotaExhaustedEvent {
            provider: "g1".into(),
            label: "k1".into(),
            used_tokens: 1000,
            max_tokens: 1000,
            window_ends_secs: 3600,
        };

        // 未经 model_registry 证实整组耗尽时不切组
        assert_eq!(
            ctrl.evaluate_quota_exhausted(&q, &cfg, &en, &HashSet::new(), true),
            FailoverOutcome::None
        );

        // 证实整组耗尽后触发切换；失败释放锁后可重试，成功后进入 60s 防抖
        let drained = enabled(&["g1"]);
        let first = ctrl.evaluate_quota_exhausted(&q, &cfg, &en, &drained, true);
        assert!(matches!(first, FailoverOutcome::Switch(_)));
        // 飞行中去重
        assert_eq!(
            ctrl.evaluate_quota_exhausted(&q, &cfg, &en, &drained, true),
            FailoverOutcome::None
        );
        ctrl.record_switch_committed();
        assert_eq!(
            ctrl.evaluate_quota_exhausted(&q, &cfg, &en, &drained, true),
            FailoverOutcome::None
        );
    }
}
