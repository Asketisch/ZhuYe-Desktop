//! 跨模型组 Failover 决策器（自 `policy.rs` 拆出，守 ≤ 500 行预算）。
//!
//! 切组只认「模型组级」证据，目标选择严格按配置声明顺序，两者都收窄误切面：
//!
//! - **触发源**
//!   - `Routing(GroupDrained)`：引擎配额轮询证实整组额度耗尽（`from_credential` 装组 id）；
//!   - `QuotaExhausted`：事件声明额度耗尽，且经模型注册表复核整组凭据均处于活跃冷却；
//!   - `Error`：按 `details.tried[].outcome` 与上游 `zhuye_llm::classify_exhaustion` 三分判决
//!     （硬耗尽 / 上游不可用 / 临时冷却），仅硬耗尽与上游不可用切组，判决细节见
//!     [`crate::stores::failover_verdict`]。
//! - **目标选择**：严格按 `[routing.main].fallbacks` 声明顺序取第一个可用组；跳过未声明、
//!   已禁用、整组耗尽、近期切换失败、仍在失效记忆期内、无凭据或无可用模型的组。绝不盲选。
//! - **临时冷却不切组**：单凭据组一次 429 即被上游冷却 ≥ 60s 并以
//!   `ALL_CREDENTIALS_EXHAUSTED [tried: rate_limited]` 收尾，冷却结束即自愈；
//!   把它当额度耗尽切走，会把用户从可用提供商挪到未经验证的组。
//! - **防抖**：60s 窗口仅在异步切组真正落盘成功后开启；落盘失败只短暂拉黑目标组。

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_llm::CooldownReason;
use zhuye_protocol::event_msg::{QuotaExhaustedEvent, RoutingEvent, RoutingEventKind};

pub use crate::stores::failover_verdict::{
    is_transient_cooldown, ErrorSignal, Verdict, VerdictMemory,
};

/// 两次自动切组之间的最小间隔。
const FAILOVER_DEBOUNCE: Duration = Duration::from_secs(60);
/// 切组落盘失败后目标组的短暂拉黑时长。
const FAILED_GROUP_COOLDOWN: Duration = Duration::from_secs(60);
/// 「无可用备用组」提示的最小间隔。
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
    NoFallback {
        from_group: String,
        reason: String,
    },
}

/// 一次评估所需的上下文：配置快照、可用组集合与用户偏好。
pub struct FailoverContext<'a> {
    /// 当前生效的配置快照。
    pub cfg: &'a ZhuyeConfig,
    /// 目录中已启用的模型组 id。
    pub enabled_groups: &'a HashSet<String>,
    /// 已确认整组凭据耗尽的模型组 id。
    pub drained_groups: &'a HashSet<String>,
    /// 用户是否开启自动切组。
    pub auto_failover: bool,
}

/// 跨模型组 Failover 决策器：记录防抖窗口、飞行锁与各组失效记忆。
#[derive(Debug, Default)]
pub struct PlanFailoverController {
    /// 上次切组落盘成功时刻（60s 防抖窗口起点）。
    last_switch_at: Option<Instant>,
    /// 正在落盘的切组目标，防止并发重复触发。
    in_flight_target: Option<String>,
    /// 近期切组落盘失败的目标组。
    recently_failed_groups: HashMap<String, Instant>,
    /// 上次「无可用备用组」提示的时刻。
    last_no_fallback: Option<(String, Instant)>,
    /// 各模型组最近一次错误判决与时刻。
    verdicts: VerdictMemory,
}

impl PlanFailoverController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 评估 `Routing(GroupDrained | SpecFallback)` 事件。
    ///
    /// `cooldown_reasons` 为该组当前仍处于活跃期的真实冷却原因（无注册表快照时传 `None`），
    /// 避免纯 429 / 529 被误判成整组耗尽，也避免先前的 `Transient` 记忆吞掉随后真正到达的
    /// 配额耗尽。
    pub fn evaluate_routing(
        &mut self,
        ev: &RoutingEvent,
        ctx: &FailoverContext<'_>,
        cooldown_reasons: Option<&[CooldownReason]>,
    ) -> FailoverOutcome {
        self.evaluate_routing_at(ev, ctx, cooldown_reasons, Instant::now())
    }

    /// [`Self::evaluate_routing`] 的可注入时刻版本（单测用固定时刻复现记忆窗口）。
    pub fn evaluate_routing_at(
        &mut self,
        ev: &RoutingEvent,
        ctx: &FailoverContext<'_>,
        cooldown_reasons: Option<&[CooldownReason]>,
        now: Instant,
    ) -> FailoverOutcome {
        if !ctx.auto_failover {
            return FailoverOutcome::None;
        }
        match ev.kind {
            RoutingEventKind::GroupDrained => {
                let drained = ev.from_credential.as_deref().unwrap_or("").trim();
                let active = resolve_active_group(None, ctx.cfg);
                if active.is_empty() || drained != active {
                    return FailoverOutcome::None;
                }
                // 真实冷却原因优先于事件语义：整组只是被临时冷却时切走没有意义。
                if let Some(reasons) = cooldown_reasons
                    && !reasons.is_empty()
                    && reasons.iter().all(is_transient_cooldown)
                {
                    return FailoverOutcome::None;
                }
                self.evaluate_active_drained(&active, &ev.reason, ctx, now)
            }
            RoutingEventKind::SpecFallback => {
                // `SpecFallback` 是请求期同回合内已完成的 spec 切换，只作临时提示，
                // 绝不篡改 `[active].group`。
                let from_group = resolve_active_group(None, ctx.cfg);
                let target_spec = ev.to_credential.as_deref().unwrap_or("").trim();
                let to_group = target_spec.split('/').next().unwrap_or("").trim();
                if to_group.is_empty() || to_group == from_group {
                    return FailoverOutcome::None;
                }
                FailoverOutcome::TemporaryFallback {
                    from_group,
                    to_group: to_group.to_string(),
                    reason: ev.reason.clone(),
                }
            }
            _ => FailoverOutcome::None,
        }
    }

    /// 评估 `QuotaExhausted` 事件：仅当命中当前活跃组且经模型注册表证实整组耗尽时才触发。
    pub fn evaluate_quota_exhausted(
        &mut self,
        ev: &QuotaExhaustedEvent,
        ctx: &FailoverContext<'_>,
    ) -> FailoverOutcome {
        self.evaluate_quota_exhausted_at(ev, ctx, Instant::now())
    }

    /// [`Self::evaluate_quota_exhausted`] 的可注入时刻版本。
    pub fn evaluate_quota_exhausted_at(
        &mut self,
        ev: &QuotaExhaustedEvent,
        ctx: &FailoverContext<'_>,
        now: Instant,
    ) -> FailoverOutcome {
        if !ctx.auto_failover {
            return FailoverOutcome::None;
        }
        let active = resolve_active_group(None, ctx.cfg);
        if active.is_empty() || ev.provider.trim() != active {
            return FailoverOutcome::None;
        }
        if !ctx.drained_groups.contains(&active) {
            return FailoverOutcome::None;
        }
        let reason = format!("quota_exhausted:{}/{}", ev.provider, ev.label);
        self.evaluate_active_drained(&active, &reason, ctx, now)
    }

    /// 按错误信号判决是否需要持久化切换 `[active].group`。
    ///
    /// 单次 `AUTH_FAILED` / HTTP `401` 显式排除以免掩盖密钥无效；全池均因鉴权失败收尾的
    /// `ALL_CREDENTIALS_EXHAUSTED [tried: auth]` 仍按硬耗尽切组。
    pub fn evaluate_error(
        &mut self,
        signal: ErrorSignal<'_>,
        current_group: Option<&str>,
        ctx: &FailoverContext<'_>,
    ) -> FailoverOutcome {
        self.evaluate_error_at(signal, current_group, ctx, Instant::now())
    }

    /// [`Self::evaluate_error`] 的可注入时刻版本。
    pub fn evaluate_error_at(
        &mut self,
        signal: ErrorSignal<'_>,
        current_group: Option<&str>,
        ctx: &FailoverContext<'_>,
        now: Instant,
    ) -> FailoverOutcome {
        if !ctx.auto_failover {
            return FailoverOutcome::None;
        }
        let from = resolve_active_group(current_group, ctx.cfg);
        match self.verdicts.judge(signal, &from, now) {
            None | Some(Verdict::Transient) => FailoverOutcome::None,
            Some(Verdict::Hard) | Some(Verdict::Outage) => {
                self.evaluate_active_drained(&from, signal.message, ctx, now)
            }
        }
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

    /// 活跃组已确认耗尽 / 不可用：在声明的 fallback 顺序里挑一个可用组，否则报无备用组。
    fn evaluate_active_drained(
        &mut self,
        active_group: &str,
        reason: &str,
        ctx: &FailoverContext<'_>,
        now: Instant,
    ) -> FailoverOutcome {
        self.recently_failed_groups
            .retain(|_, at| now.duration_since(*at) < FAILED_GROUP_COOLDOWN);
        if self.in_flight_target.is_some() {
            return FailoverOutcome::None;
        }
        if let Some(prev) = self.last_switch_at
            && now.duration_since(prev) < FAILOVER_DEBOUNCE
        {
            return FailoverOutcome::None;
        }
        if let Some(target) = pick_fallback_group(
            ctx.cfg,
            active_group,
            ctx.enabled_groups,
            ctx.drained_groups,
            &self.recently_failed_groups,
            &self.verdicts,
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
}

/// 解析当前活跃模型组 id：显式参数 → `[active].group` → `resolved_model_spec` 前缀 → 首个声明组。
fn resolve_active_group(current_group: Option<&str>, cfg: &ZhuyeConfig) -> String {
    if let Some(g) = current_group.map(str::trim).filter(|s| !s.is_empty()) {
        return g.to_string();
    }
    if let Some(g) = cfg
        .active
        .group
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return g.to_string();
    }
    if let Some(spec) = cfg.resolved_model_spec()
        && let Some((g, _)) = spec.split_once('/')
        && !g.trim().is_empty()
    {
        return g.trim().to_string();
    }
    cfg.model_group
        .first()
        .map(|g| g.id.clone())
        .unwrap_or_default()
}

/// 按 `[routing.main].fallbacks` 声明顺序挑第一个可用组。
fn pick_fallback_group(
    cfg: &ZhuyeConfig,
    from_group: &str,
    enabled_groups: &HashSet<String>,
    drained_groups: &HashSet<String>,
    recently_failed: &HashMap<String, Instant>,
    verdicts: &VerdictMemory,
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
        if is_group_usable(
            group,
            enabled_groups,
            drained_groups,
            recently_failed,
            verdicts,
            now,
        ) {
            return Some(gid.to_string());
        }
    }
    None
}

/// 候选组是否可用：已启用、未整组耗尽、未在失效记忆期内、有凭据且有可用模型。
fn is_group_usable(
    group: &ModelGroupSection,
    enabled_groups: &HashSet<String>,
    drained_groups: &HashSet<String>,
    recently_failed: &HashMap<String, Instant>,
    verdicts: &VerdictMemory,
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
    if verdicts.is_avoided(gid, now) {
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
#[path = "failover_tests.rs"]
mod tests;
