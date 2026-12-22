//! 跨模型组 Failover 决策器（自 `policy.rs` 拆出，守 ≤ 500 行预算）：
//! 按 `EventMsg::Error` / `RoutingEvent` 判定是否持久化切换 `[active].group`。
//!
//! 切组只认两类模型组级证据，并按组记忆判决：
//! - **硬耗尽**（`tried[].outcome` 为 `quota_exhausted` / `auth`，或上游 `classify_exhaustion`
//!   命中的 4xx 耗尽 / `INVALID_REQUEST` 计费文案 / 未知错误强耗尽词）：
//!   不自愈，立即切组；记忆 1 小时（与上游耗尽冷却同长），期间不作为候选。
//! - **上游不可用**（5xx / 网络不通 / 重试预算耗尽）：切组并记忆 10 分钟，
//!   候选筛选跳过失效组；全部候选都失效则原地不动，避免来回弹跳。
//!
//! **临时冷却不切组**：单凭据组一次 429 就会被上游冷却 ≥ 60s 并以
//! `ALL_CREDENTIALS_EXHAUSTED [tried: rate_limited]` 收尾，冷却结束即自愈；
//! 把它当额度耗尽切走，会把用户从可用提供商永久挪到别的组。随后的
//! `(0 tried)`（请求到来时凭据全在冷却中，一个都没试）没有新证据，仅沿用该组
//! 未过期的上一份判决（不刷新过期时间）。请求级失败（上下文超长 / 4xx / 参数错）
//! 与 `GOAL_*` 业务事件同样不切组。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use zhuye_config::ZhuyeConfig;
use zhuye_llm::CooldownReason;
use zhuye_protocol::event_msg::{RoutingEvent, RoutingEventKind};

/// 两次自动切组之间的最小间隔。
const FAILOVER_DEBOUNCE: Duration = Duration::from_secs(60);
/// 临时冷却判决的记忆时长：覆盖上游默认 60s 冷却与重试缓冲，避免长期吞掉后续真耗尽信号。
const TRANSIENT_VERDICT_TTL: Duration = Duration::from_secs(3 * 60);
/// 上游不可用判决的记忆时长：覆盖网关抖动窗口，期间不把该组选为切组目标。
const OUTAGE_VERDICT_TTL: Duration = Duration::from_secs(10 * 60);
/// 硬耗尽判决的记忆时长：与上游耗尽冷却 `EXHAUSTION_COOLDOWN`（1 小时）对齐。
const HARD_VERDICT_TTL: Duration = Duration::from_secs(60 * 60);

/// 未知顶层错误码的强耗尽兜底词表（已知错误码走精确分支与 `zhuye_llm::classify_exhaustion`）。
const FALLBACK_HARD_PATTERNS: &[&str] = &[
    "all_credentials_exhausted",
    "usage limit",
    "usagelimit",
    "insufficient_quota",
    "insufficient_balance",
    "credit_balance_too_low",
    "credit_balance_exhausted",
    "resource_exhausted",
    "quota_exceeded",
    "额度已用完",
    "额度用尽",
    "余额不足",
    "余额已用尽",
    "配额已用尽",
];

/// 硬耗尽：`ALL_CREDENTIALS_EXHAUSTED.details.tried[].outcome`（同上游 `outcome_code`）。
const HARD_OUTCOMES: &[&str] = &["quota_exhausted", "auth"];
/// 上游不可用：服务端 5xx、传输失败、就地重试预算耗尽。
const OUTAGE_OUTCOMES: &[&str] = &[
    "provider_5xx",
    "network",
    "max_attempts",
    "retry_budget_exhausted",
];
/// 临时冷却：上游把凭据冷却一段时间后自动恢复。
const TRANSIENT_OUTCOMES: &[&str] = &["rate_limited", "overloaded"];
/// 上游 `error_code`：传输失败 / 重试预算耗尽（消息即「请检查网络 / 端点可用性」）。
const OUTAGE_CODES: &[&str] = &["NETWORK_ERROR", "MAX_ATTEMPTS", "RETRY_BUDGET_EXHAUSTED"];

/// 额度耗尽与跨组自动切换候选决策。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailoverDecision {
    pub from_group: String,
    pub to_group: String,
    pub reason: String,
}

/// 一次失败的原始载荷（`EventMsg::Error` 的归约投影）。
#[derive(Debug, Clone, Copy)]
pub struct ErrorSignal<'a> {
    pub code: &'a str,
    pub message: &'a str,
    pub details: Option<&'a Value>,
}

/// 一次模型调用失败对出错模型组的判决。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// 额度 / 鉴权耗尽：不自愈，必须切组。
    Hard,
    /// 上游不可用：切组，并在记忆期内把该组从候选中剔除。
    Outage,
    /// 临时冷却：不切组，仅记忆以解释随后的 `(0 tried)`。
    Transient,
}

impl Verdict {
    fn ttl(self) -> Duration {
        match self {
            Verdict::Hard => HARD_VERDICT_TTL,
            Verdict::Outage => OUTAGE_VERDICT_TTL,
            Verdict::Transient => TRANSIENT_VERDICT_TTL,
        }
    }
}

#[derive(Debug, Default)]
pub struct PlanFailoverController {
    last_switch_at: Option<Instant>,
    /// 各模型组最近一次判决与时刻：`(0 tried)` 无新证据时沿用，候选筛选时剔除失效组。
    verdicts: HashMap<String, (Verdict, Instant)>,
}

impl PlanFailoverController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 评估 `Routing(GroupDrained | SpecFallback)` 是否需要持久化切换 `[active].group`。
    ///
    /// `cooldown_reasons` 为该组当前仍处于活跃期的真实冷却原因（无 registry 快照时传 `None`），
    /// 避免 `SmartSwitchController::drained_groups` 把纯 429/529 误报为耗尽，也避免先前的
    /// `Transient` 记忆吞掉随后真正到达的配额耗尽。
    pub fn evaluate_routing(
        &mut self,
        ev: &RoutingEvent,
        cfg: &ZhuyeConfig,
        enabled: bool,
        cooldown_reasons: Option<&[CooldownReason]>,
    ) -> Option<FailoverDecision> {
        self.evaluate_routing_at(ev, cfg, enabled, cooldown_reasons, Instant::now())
    }

    /// 按错误判定是否需要持久化切换 `[active].group`。
    ///
    /// 单次 `AUTH_FAILED` / HTTP `401` 显式排除以免掩盖密钥无效；全池均因鉴权失败收尾的
    /// `ALL_CREDENTIALS_EXHAUSTED [tried: auth]` 仍按硬耗尽切组。
    pub fn evaluate_error(
        &mut self,
        signal: ErrorSignal<'_>,
        current_group: Option<&str>,
        cfg: &ZhuyeConfig,
        enabled: bool,
    ) -> Option<FailoverDecision> {
        self.evaluate_error_at(signal, current_group, cfg, enabled, Instant::now())
    }

    fn evaluate_routing_at(
        &mut self,
        ev: &RoutingEvent,
        cfg: &ZhuyeConfig,
        enabled: bool,
        cooldown_reasons: Option<&[CooldownReason]>,
        now: Instant,
    ) -> Option<FailoverDecision> {
        if !enabled {
            return None;
        }
        match ev.kind {
            RoutingEventKind::GroupDrained => {
                let drained = ev.from_credential.as_deref().unwrap_or("");
                let skip = match cooldown_reasons.filter(|r| !r.is_empty()) {
                    Some(reasons) => reasons.iter().all(is_transient_cooldown),
                    None => self.remembered(drained, now) == Some(Verdict::Transient),
                };
                if skip {
                    return None;
                }
                self.pick_and_commit(drained, None, &ev.reason, cfg, now)
            }
            RoutingEventKind::SpecFallback => {
                let target_spec = ev.to_credential.as_deref()?;
                let target_group = target_spec.split('/').next()?;
                let current_group = resolve_active_group(None, cfg);
                if target_group.is_empty() || target_group == current_group {
                    return None;
                }
                // 单凭据 429 也会经 `OnModelPoolExhausted` 发出 `SpecFallback`（reason 同为
                // `all_credentials_exhausted`）：已知处于临时冷却期时不持久化切组。
                if self.remembered(&current_group, now) == Some(Verdict::Transient) {
                    return None;
                }
                self.pick_and_commit(&current_group, Some(target_group), &ev.reason, cfg, now)
            }
            _ => None,
        }
    }

    fn evaluate_error_at(
        &mut self,
        signal: ErrorSignal<'_>,
        current_group: Option<&str>,
        cfg: &ZhuyeConfig,
        enabled: bool,
        now: Instant,
    ) -> Option<FailoverDecision> {
        if !enabled || is_auth_error(signal) {
            return None;
        }
        let from = resolve_active_group(current_group, cfg);
        match self.judge(signal, &from, now)? {
            Verdict::Transient => None,
            Verdict::Hard | Verdict::Outage => {
                self.pick_and_commit(&from, None, signal.message, cfg, now)
            }
        }
    }

    /// 判定失败成因并按组记忆；`None` 表示与模型组无关的失败（不切组）。
    fn judge(&mut self, signal: ErrorSignal<'_>, group: &str, now: Instant) -> Option<Verdict> {
        let verdict = if signal.code == "ALL_CREDENTIALS_EXHAUSTED" {
            let outcomes = tried_outcomes(signal.details);
            if outcomes.is_empty() {
                // `(0 tried)` 无新证据：仅复用未过期的旧判决，不刷新时间戳以免记忆永不过期。
                return self.remembered(group, now);
            }
            verdict_from_outcomes(&outcomes)?
        } else {
            classify_top_level_error(signal)?
        };
        // 避免瞬态冷却覆盖仍在记忆期内的硬耗尽判决（例如多凭据池里另一把 key 刚吃 429）。
        if verdict == Verdict::Transient && self.remembered(group, now) == Some(Verdict::Hard) {
            return Some(Verdict::Hard);
        }
        // 顺手清掉已过期的记忆，避免映射随时间无限增长。
        self.verdicts
            .retain(|_, (v, at)| now.duration_since(*at) < v.ttl());
        self.verdicts.insert(group.to_string(), (verdict, now));
        Some(verdict)
    }

    /// 该组仍在记忆期内的判决。
    fn remembered(&self, group: &str, now: Instant) -> Option<Verdict> {
        self.verdicts
            .get(group)
            .filter(|(v, at)| now.duration_since(*at) < v.ttl())
            .map(|(v, _)| *v)
    }

    /// 该组在记忆期内被判定为不可用（硬耗尽或上游不可用）——切组时跳过。
    fn is_avoided(&self, group: &str, now: Instant) -> bool {
        self.remembered(group, now)
            .is_some_and(|v| !matches!(v, Verdict::Transient))
    }

    fn pick_and_commit(
        &mut self,
        from_group: &str,
        target_hint: Option<&str>,
        reason: &str,
        cfg: &ZhuyeConfig,
        now: Instant,
    ) -> Option<FailoverDecision> {
        if let Some(prev) = self.last_switch_at
            && now.duration_since(prev) < FAILOVER_DEBOUNCE
        {
            return None;
        }
        let usable = |group_id: &str| !self.is_avoided(group_id, now);
        let target = target_hint
            .filter(|t| {
                !t.is_empty()
                    && *t != from_group
                    && usable(t)
                    && cfg.model_group.iter().any(|g| g.id == *t)
            })
            .map(str::to_string)
            .or_else(|| pick_next_usable_group(cfg, from_group, usable))?;

        self.last_switch_at = Some(now);
        Some(FailoverDecision {
            from_group: from_group.to_string(),
            to_group: target,
            reason: reason.to_string(),
        })
    }
}

/// 是否为纯瞬态冷却原因（冷却结束即自愈，不代表组已耗尽）。
fn is_transient_cooldown(reason: &CooldownReason) -> bool {
    matches!(
        reason,
        CooldownReason::RateLimited { .. }
            | CooldownReason::Overloaded
            | CooldownReason::HalfOpenProbe
    )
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

/// 单次鉴权错误排除（避免掩盖密钥无效；不误伤消息中含 `401` 数字串的 request id / 端口）。
fn is_auth_error(signal: ErrorSignal<'_>) -> bool {
    if signal.code == "AUTH_FAILED" {
        return true;
    }
    if signal.code == "PROVIDER_ERROR" && parse_provider_status(signal.message) == Some(401) {
        return true;
    }
    signal.message.to_ascii_lowercase().contains("unauthorized")
}

/// 对非 `ALL_CREDENTIALS_EXHAUSTED` 顶层错误分类：优先按精确错误码与上游 `classify_exhaustion` 判决。
fn classify_top_level_error(signal: ErrorSignal<'_>) -> Option<Verdict> {
    if OUTAGE_CODES.contains(&signal.code) {
        return Some(Verdict::Outage);
    }
    if signal.code == "PROVIDER_ERROR" {
        let (status, body) = parse_provider_error(signal.message)?;
        return if status >= 500 {
            // 与上游 `retry.rs` 一致：5xx 即便带计费词也归入不可用/短冷却，不升级为 1h 硬耗尽。
            Some(Verdict::Outage)
        } else if (400..500).contains(&status)
            && zhuye_llm::classify_exhaustion(status, body).is_some()
        {
            Some(Verdict::Hard)
        } else {
            None
        };
    }
    if signal.code == "INVALID_REQUEST" {
        let body = signal
            .message
            .strip_prefix("invalid request: ")
            .unwrap_or(signal.message);
        return zhuye_llm::classify_exhaustion(400, body).map(|_| Verdict::Hard);
    }
    // 已知临时/请求级/Goal 业务错误码（如 `GOAL_VERIFY_FAILED` 可能包裹独立校验模型的报错）一律不切主组。
    if matches!(
        signal.code,
        "RATE_LIMITED"
            | "OVERLOADED"
            | "CONTEXT_TOO_LONG"
            | "CANCELLED"
            | "SSE_PARSE_ERROR"
            | "INTERNAL_ERROR"
            | "TRAFFIC_TRANSFORM_BLOCKED"
    ) || signal.code.starts_with("GOAL_")
    {
        return None;
    }
    let haystack = haystack(signal);
    FALLBACK_HARD_PATTERNS
        .iter()
        .any(|pat| haystack.contains(pat))
        .then_some(Verdict::Hard)
}

/// `ALL_CREDENTIALS_EXHAUSTED.details.tried[].outcome` 列表（空 = `(0 tried)`）。
fn tried_outcomes(details: Option<&Value>) -> Vec<&str> {
    details
        .and_then(|d| d.get("tried"))
        .and_then(Value::as_array)
        .map(|tried| {
            tried
                .iter()
                .filter_map(|t| t.get("outcome").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default()
}

/// 取最严重的一类判决：硬耗尽 > 上游不可用 > 临时冷却；都不命中则 `None`。
fn verdict_from_outcomes(outcomes: &[&str]) -> Option<Verdict> {
    if outcomes.iter().any(|o| HARD_OUTCOMES.contains(o)) {
        Some(Verdict::Hard)
    } else if outcomes.iter().any(|o| OUTAGE_OUTCOMES.contains(o)) {
        Some(Verdict::Outage)
    } else if outcomes.iter().any(|o| TRANSIENT_OUTCOMES.contains(o)) {
        Some(Verdict::Transient)
    } else {
        None
    }
}

/// 错误码 + 消息 + details 的小写拼接，供未知错误强耗尽词表匹配。
fn haystack(signal: ErrorSignal<'_>) -> String {
    format!(
        "{} {} {}",
        signal.code,
        signal.message,
        signal.details.map(Value::to_string).unwrap_or_default()
    )
    .to_ascii_lowercase()
}

/// 解析 `LlmError::Provider` 的 `provider error: <status> <body>` 载荷。
fn parse_provider_error(message: &str) -> Option<(u16, &str)> {
    const PREFIX: &str = "provider error: ";
    let rest =
        if message.len() >= PREFIX.len() && message[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) {
            &message[PREFIX.len()..]
        } else {
            return None;
        };
    let (status_str, body) = match rest.split_once(char::is_whitespace) {
        Some((s, b)) => (s, b.trim_start()),
        None => (rest, ""),
    };
    Some((status_str.parse::<u16>().ok()?, body))
}

fn parse_provider_status(message: &str) -> Option<u16> {
    parse_provider_error(message).map(|(status, _)| status)
}

fn pick_next_usable_group(
    cfg: &ZhuyeConfig,
    exclude_group: &str,
    usable: impl Fn(&str) -> bool,
) -> Option<String> {
    cfg.model_group
        .iter()
        .find(|g| {
            g.id != exclude_group
                && usable(&g.id)
                && (!g.api_key.as_deref().unwrap_or("").trim().is_empty()
                    || g.credentials.iter().any(|c| !c.api_key.trim().is_empty())
                    || g.endpoint == "ollama")
        })
        .map(|g| g.id.clone())
}

#[cfg(test)]
#[path = "failover_tests.rs"]
mod tests;
