//! Failover 错误判决：把一次模型调用失败归约为「硬耗尽 / 上游不可用 / 临时冷却」三类，
//! 并按模型组记忆，供跨模型组 Failover 决策器判定是否需要切组。
//!
//! - **硬耗尽**（`quota_exhausted` / `auth`，或上游 `classify_exhaustion` 命中的 4xx 耗尽 /
//!   `INVALID_REQUEST` 计费文案）：不自愈，立即切组；记忆 1 小时（与上游耗尽冷却同长）。
//! - **上游不可用**（5xx / 网络不通 / 重试预算耗尽）：切组并记忆 10 分钟，
//!   候选筛选跳过失效组；全部候选都失效则原地不动，避免来回弹跳。
//! - **临时冷却**（`rate_limited` / `overloaded`）：切组无意义（冷却结束即自愈），仅记忆。
//!
//! 请求级失败（上下文超长 / 4xx / 参数错）与 `GOAL_*` 业务事件一律不切组。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use zhuye_llm::CooldownReason;

/// 临时冷却判决的记忆时长：覆盖上游默认 60s 冷却与重试缓冲，避免长期吞掉后续真耗尽信号。
pub const TRANSIENT_VERDICT_TTL: Duration = Duration::from_secs(3 * 60);
/// 上游不可用判决的记忆时长：覆盖网关抖动窗口，期间不把该组选为切组目标。
pub const OUTAGE_VERDICT_TTL: Duration = Duration::from_secs(10 * 60);
/// 硬耗尽判决的记忆时长：与上游耗尽冷却 `EXHAUSTION_COOLDOWN`（1 小时）对齐。
pub const HARD_VERDICT_TTL: Duration = Duration::from_secs(60 * 60);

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

/// 一次失败的原始载荷（`EventMsg::Error` 的归约投影）。
#[derive(Debug, Clone, Copy)]
pub struct ErrorSignal<'a> {
    pub code: &'a str,
    pub message: &'a str,
    pub details: Option<&'a Value>,
}

/// 一次模型调用失败对出错模型组的判决。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// 额度 / 鉴权耗尽：不自愈，必须切组。
    Hard,
    /// 上游不可用：切组，并在记忆期内把该组从候选中剔除。
    Outage,
    /// 临时冷却：不切组，仅记忆以解释随后的 `(0 tried)`。
    Transient,
}

impl Verdict {
    /// 该判决的记忆时长。
    pub fn ttl(self) -> Duration {
        match self {
            Verdict::Hard => HARD_VERDICT_TTL,
            Verdict::Outage => OUTAGE_VERDICT_TTL,
            Verdict::Transient => TRANSIENT_VERDICT_TTL,
        }
    }
}

/// 各模型组最近一次判决与时刻的记忆表。
#[derive(Debug, Default)]
pub struct VerdictMemory {
    verdicts: HashMap<String, (Verdict, Instant)>,
}

impl VerdictMemory {
    /// 判定失败成因并按组记忆；`None` 表示与模型组无关的失败（不切组）。
    pub fn judge(&mut self, signal: ErrorSignal<'_>, group: &str, now: Instant) -> Option<Verdict> {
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
    pub fn remembered(&self, group: &str, now: Instant) -> Option<Verdict> {
        self.verdicts
            .get(group)
            .filter(|(v, at)| now.duration_since(*at) < v.ttl())
            .map(|(v, _)| *v)
    }

    /// 该组在记忆期内被判定为不可用（硬耗尽或上游不可用）——切组时跳过。
    pub fn is_avoided(&self, group: &str, now: Instant) -> bool {
        self.remembered(group, now)
            .is_some_and(|v| !matches!(v, Verdict::Transient))
    }
}

/// 是否为纯瞬态冷却原因（冷却结束即自愈，不代表组已耗尽）。
pub fn is_transient_cooldown(reason: &CooldownReason) -> bool {
    matches!(
        reason,
        CooldownReason::RateLimited { .. }
            | CooldownReason::Overloaded
            | CooldownReason::HalfOpenProbe
    )
}

/// 单次鉴权错误排除（避免掩盖密钥无效；不误伤消息中含 `401` 数字串的 request id / 端口）。
fn is_auth_error(signal: ErrorSignal<'_>) -> bool {
    if signal.code == "AUTH_FAILED" {
        return true;
    }
    if signal.code == "PROVIDER_ERROR" {
        // 修复原因/依据：收紧 unauthorized 子串匹配至 PROVIDER_ERROR，避免普通工具/网络错误文本误判为密钥失效。
        return parse_provider_status(signal.message) == Some(401)
            || signal.message.to_ascii_lowercase().contains("unauthorized");
    }
    false
}

/// 对非 `ALL_CREDENTIALS_EXHAUSTED` 顶层错误分类：优先按精确错误码与上游 `classify_exhaustion` 判决。
fn classify_top_level_error(signal: ErrorSignal<'_>) -> Option<Verdict> {
    // 单次鉴权失败不切组（避免掩盖密钥无效）；全池均因鉴权失败收尾的
    // `ALL_CREDENTIALS_EXHAUSTED [tried: auth]` 仍按硬耗尽处理。
    if is_auth_error(signal) {
        return None;
    }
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

#[cfg(test)]
#[path = "failover_verdict_tests.rs"]
mod tests;
