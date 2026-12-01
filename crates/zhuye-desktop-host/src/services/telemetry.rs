//! 遥测与观测宿主服务 —— Activity 审计时间线、Session 统计/费率卡、Traces/Span 树与 Media 截屏处理。

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
pub use zhuye_app_core::activity::{ActivityEvent, ActivityFilter, ActivityKind, ActivityLevel};
pub use zhuye_app_core::media::{
    BackendCapability, ComputerBackend, ComputerUseAction, ImageBackend, ImageFormat,
    ImageProcessResult, ImageProcessSpec, MediaAsset,
};
pub use zhuye_app_core::stats::{ModelUsage, SessionStats};
pub use zhuye_app_core::traces::{
    DEFAULT_LIMIT, DEFAULT_SPAN_DAYS, SpanLogFile, TraceCall, TraceSessionSummary, TraceSpan,
};
pub use zhuye_llm::providers::pricing::RateCard;
use zhuye_protocol::ThreadId;

use crate::error::{HostError, HostResult};
use crate::media_backend::{RealComputerBackend, RealImageBackend};
use crate::state::MinimalAgent;

/// Activity 查询过滤器。
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActivityQueryFilter {
    pub kind: Option<ActivityKind>,
    pub level: Option<ActivityLevel>,
    pub actor_id: Option<String>,
    pub team_name: Option<String>,
    pub since_ms: Option<u64>,
    pub limit: Option<usize>,
}

/// 每日活动热度桶（近 91 天热力图数据源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyActivityBucket {
    pub date: String,
    pub count: usize,
}

/// 媒体与键鼠控制后端能力摘要。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCapabilities {
    pub image_backend: String,
    pub computer_backend: String,
    pub note: String,
}

// ── Activity ────────────────────────────────────────────────────────────

/// 列出经过滤的内存+磁盘 Activity 审计事件。
pub fn list_activity(agent: &MinimalAgent, filter: ActivityQueryFilter) -> Vec<ActivityEvent> {
    let f = ActivityFilter {
        kind: filter.kind,
        level: filter.level,
        actor_id: filter.actor_id,
        team_name: filter.team_name,
        since_ms: filter.since_ms,
        limit: filter.limit,
    };
    agent.activity_log().get().list(&f)
}

/// 按 `@mention` 关键字检索 Activity 事件。
pub fn search_activity(agent: &MinimalAgent, query: &str) -> Vec<ActivityEvent> {
    agent.activity_log().get().search_mentions(query)
}

/// 清空内存 Activity 缓冲（不删磁盘 append-only 日志）。
pub fn clear_activity(agent: &MinimalAgent) {
    agent.activity_log().clear_memory();
}

/// 返回当前内存 Activity 条数。
pub fn activity_count(agent: &MinimalAgent) -> usize {
    agent.activity_log().len()
}

// ── Stats & Usage ───────────────────────────────────────────────────────

/// 查询指定会话的 Token / 压缩节省 / 记忆访问统计。
pub fn session_stats(session_id: &str) -> HostResult<Option<SessionStats>> {
    let tid = ThreadId::parse_str(session_id.trim()).map_err(|e| HostError {
        msg: format!("invalid session id '{session_id}': {e}"),
    })?;
    Ok(zhuye_app_core::stats::session_stats(&tid))
}

/// 汇总全部分布式会话的模型级用量（按总 token 降序）。
pub fn all_model_usage() -> Vec<ModelUsage> {
    zhuye_app_core::stats::all_model_usage()
}

/// 批量查询模型公开定价费率卡。
pub fn rate_cards(models: &[String]) -> Vec<RateCard> {
    zhuye_llm::providers::pricing::rate_cards(models)
}

/// 计算近 91 天的每日会话活跃计数，用于本地使用热力图。
pub fn daily_activity_buckets() -> Vec<DailyActivityBucket> {
    let sessions = zhuye_rollout::index::list_sessions(&zhuye_rollout::path::default_base())
        .unwrap_or_default();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for s in sessions {
        let day = s.started_at.format("%Y-%m-%d").to_string();
        *counts.entry(day).or_insert(0) += 1;
    }
    let today = Utc::now().date_naive();
    let start = today - Duration::days(90);
    let mut out = Vec::with_capacity(91);
    let mut cur = start;
    while cur <= today {
        let key = cur.format("%Y-%m-%d").to_string();
        let count = counts.get(&key).copied().unwrap_or(0);
        out.push(DailyActivityBucket { date: key, count });
        cur += Duration::days(1);
    }
    out
}

// ── Traces & Spans ──────────────────────────────────────────────────────

/// 列出有 model-io 审计记录的会话摘要。
pub fn list_traces(limit: Option<usize>) -> Vec<TraceSessionSummary> {
    zhuye_app_core::traces::list_traces(limit.unwrap_or(DEFAULT_LIMIT))
}

/// 读取指定会话（或 8 位前缀）的逐条 LLM 请求/响应明细。
pub fn get_trace(id: &str) -> HostResult<Vec<TraceCall>> {
    Ok(zhuye_app_core::traces::get_trace(id)?)
}

/// 列出最近可用 span 日志文件（按天）。
pub fn list_span_logs(days: Option<usize>) -> Vec<SpanLogFile> {
    zhuye_app_core::traces::list_span_logs(days.unwrap_or(DEFAULT_SPAN_DAYS))
}

/// 读取某天的 span 事件树（可选按会话 id 过滤）。
pub fn read_span_log(day: &str, session_id: Option<&str>) -> Vec<TraceSpan> {
    zhuye_app_core::traces::read_span_log(day, session_id)
}

// ── Media & Computer Use ────────────────────────────────────────────────

/// 浅扫描指定目录下的图片资产。
pub fn list_media(dir: &Path) -> HostResult<Vec<MediaAsset>> {
    Ok(zhuye_app_core::media::scan_dir_for_assets(dir)?)
}

/// 基于真实 `image` crate 执行裁剪/缩放/格式转换。
pub fn process_image(spec: &ImageProcessSpec) -> HostResult<ImageProcessResult> {
    Ok(RealImageBackend::new().process(spec)?)
}

/// 执行系统截屏并返回 Base64 编码的 PNG 字符串。
pub fn screenshot_base64() -> HostResult<String> {
    let bytes = RealComputerBackend::new().screenshot()?;
    Ok(super::agent::base64_encode(&bytes))
}

/// 执行计算机键鼠自动化动作。
pub fn execute_computer_use(action: &ComputerUseAction) -> HostResult<()> {
    RealComputerBackend::new().execute(action)?;
    Ok(())
}

/// 返回媒体与键鼠控制后端能力自检描述。
pub fn media_capabilities() -> MediaCapabilities {
    let img = RealImageBackend::new().capability();
    let cmp = RealComputerBackend::new().capability();
    MediaCapabilities {
        image_backend: format!("{img:?}").to_lowercase(),
        computer_backend: format!("{cmp:?}").to_lowercase(),
        note: match (img, cmp) {
            (BackendCapability::Full, BackendCapability::Full) => {
                "image + xcap + enigo 真实后端已就绪".into()
            }
            (BackendCapability::Full, _) => "image 后端就绪；桌面录屏/键鼠授权未就绪".into(),
            _ => "当前环境媒体后端不可用".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_activity_returns_91_days_and_activity_log_works() {
        let buckets = daily_activity_buckets();
        assert_eq!(buckets.len(), 91);
        let agent = MinimalAgent::new_empty();
        assert_eq!(activity_count(&agent), 0);
        assert!(list_activity(&agent, ActivityQueryFilter::default()).is_empty());
        let caps = media_capabilities();
        assert!(!caps.image_backend.is_empty());
    }
}
