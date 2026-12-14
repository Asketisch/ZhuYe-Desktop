//! LLM 模型榜单纯领域模型与成本-能力计算内核（与 `ZhuYe-Pages` / `LLMLeaderboards` 口径 1:1 对齐）。
//!
//! 本模块不依赖任何 GUI 框架或网络/磁盘 IO，负责：
//! - 解析 `unified_models.json` 与 `manifest.json` 开放静态数据结构；
//! - 截取自研综合能力前 `limit` 名（桌面默认 50 名）；
//! - 按输入/输出比例计算加权调用成本并求解 Pareto 最优选择线；
//! - 计算 `log(1 + cost)` 坐标轴安全边界。

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 桌面右侧栏默认仅展示的正式综合排名上限（前 50 名）。
pub const DEFAULT_TOP_LIMIT: usize = 50;

/// 远端 `unified_models.json` 顶级载荷。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnifiedModelsPayload {
    /// 协议版本号（当前 `2.0.0`）。
    #[serde(default)]
    pub schema_version: String,
    /// 上游 GitHub Actions 最近汇总生成时间（ISO-8601 UTC）。
    #[serde(default)]
    pub generated_at: Option<String>,
    /// 四大评测支柱权重与口径说明。
    #[serde(default)]
    pub methodology: Option<LeaderboardMethodology>,
    /// 全量跨榜归一化模型总数。
    #[serde(default)]
    pub model_count: usize,
    /// 达到多支柱准入门槛并取得正式排名的模型数。
    #[serde(default)]
    pub ranked_composite_count: usize,
    /// 模型明细列表。
    #[serde(default)]
    pub models: Vec<LeaderboardModel>,
}

/// 综合评分方法论元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardMethodology {
    /// 口径文字说明。
    #[serde(default)]
    pub description: Option<String>,
    /// 各评测支柱权重（如 `human_preference` / `objective_agentic`）。
    #[serde(default)]
    pub pillar_weights: BTreeMap<String, f64>,
    /// 进入正式排名的最低支柱覆盖数（默认 2）。
    #[serde(default)]
    pub min_pillars_for_official_rank: Option<u32>,
}

/// 单个模型的 API 定价、吞吐与订阅套餐参考信息。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardEconomics {
    /// 每百万输入 token 价格（美元）。
    #[serde(default)]
    pub input_usd_1m: Option<f64>,
    /// 输入价格数据来源标识。
    #[serde(default)]
    pub input_price_source: Option<String>,
    /// 输入价格最近拉取时间（ISO-8601 UTC）。
    #[serde(default)]
    pub input_price_fetched_at: Option<String>,
    /// 每百万输出 token 价格（美元）。
    #[serde(default)]
    pub output_usd_1m: Option<f64>,
    /// 输出价格数据来源标识。
    #[serde(default)]
    pub output_price_source: Option<String>,
    /// 输出价格最近拉取时间（ISO-8601 UTC）。
    #[serde(default)]
    pub output_price_fetched_at: Option<String>,
    /// 实测吞吐速度（tokens/sec）。
    #[serde(default)]
    pub tokens_per_sec: Option<f64>,
    /// 最优订阅套餐折算每百万 token 成本（美元）。
    #[serde(default)]
    pub best_sub_usd_1m: Option<f64>,
    /// 最优订阅套餐名称。
    #[serde(default)]
    pub best_sub_plan: Option<String>,
}

/// 跨榜对齐后的单个基础模型记录。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardModel {
    /// 归一化标准模型 ID。
    #[serde(default)]
    pub canonical_id: String,
    /// 可读展示名称。
    #[serde(default)]
    pub display_name: String,
    /// 归属厂商名。
    #[serde(default)]
    pub provider: String,
    /// 自研综合总榜排名（未达双支柱门槛时为 `None`）。
    #[serde(default)]
    pub composite_rank: Option<u32>,
    /// 自研综合能力得分（0~100）。
    #[serde(default)]
    pub composite_score: Option<f64>,
    /// 覆盖的独立评测支柱数（0~4）。
    #[serde(default)]
    pub pillars_covered: u32,
    /// 各评测支柱归一化得分（0~100）。
    #[serde(default)]
    pub pillar_scores: BTreeMap<String, Option<f64>>,
    /// 出现的有效评测子榜数。
    #[serde(default)]
    pub appearances: u32,
    /// 各原始榜单得分。
    #[serde(default)]
    pub scores: BTreeMap<String, Option<f64>>,
    /// 各原始榜单名次。
    #[serde(default)]
    pub ranks: BTreeMap<String, Option<u32>>,
    /// 价格与套餐经济性元数据。
    #[serde(default)]
    pub economics: LeaderboardEconomics,
}

/// 远端 `manifest.json` 顶级载荷。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ManifestPayload {
    /// 协议版本号。
    #[serde(default)]
    pub schema_version: Option<String>,
    /// 汇总生成时间（ISO-8601 UTC）。
    #[serde(default)]
    pub generated_at: Option<String>,
    /// 可公开再分发数据源总数。
    #[serde(default)]
    pub total_redistributable_sources: Option<usize>,
    /// 计入综合分的一手数据源数。
    #[serde(default)]
    pub primary_composite_sources: Option<usize>,
    /// 归一化模型总数。
    #[serde(default)]
    pub unified_model_count: Option<usize>,
    /// 正式排名模型总数。
    #[serde(default)]
    pub ranked_composite_count: Option<usize>,
    /// 各上游子榜状态明细。
    #[serde(default)]
    pub sources: Vec<ManifestSource>,
}

/// 单个上游采集源的健康与时效元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ManifestSource {
    /// 数据源唯一标识。
    #[serde(default)]
    pub id: String,
    /// 英文名称。
    #[serde(default)]
    pub name: String,
    /// 中文名称。
    #[serde(default)]
    pub name_zh: String,
    /// 是否计入自研综合能力分。
    #[serde(default)]
    pub include_in_composite: bool,
    /// 采集状态（`ok` / `stale` / `error` / `empty`）。
    #[serde(default)]
    pub status: String,
    /// 最近成功抓取时间（ISO-8601 UTC）。
    #[serde(default)]
    pub fetched_at: Option<String>,
    /// 上游数据发布日期。
    #[serde(default)]
    pub published_at: Option<String>,
}

/// 榜单数据来源通道。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataOrigin {
    /// 经由 `gh-proxy.com` 镜像通道拉取。
    RemoteProxy,
    /// 直接从 `raw.githubusercontent.com` 拉取。
    RemoteDirect,
    /// 命中或降级自本地 `~/.zhuye/cache/leaderboards/` 缓存。
    DiskCache,
}

/// 桌面侧可直接渲染的榜单快照。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaderboardSnapshot {
    /// 上游汇总数据生成时间（ISO-8601 UTC）。
    pub generated_at: Option<String>,
    /// 本机最近一次成功落盘缓存的 Unix 秒级时间戳。
    pub fetched_at_unix: u64,
    /// 全网正式排名模型总数（截取前可能超过 50）。
    pub ranked_total: usize,
    /// 跨榜对齐总模型数。
    pub model_total: usize,
    /// 截取后的前 50 名正式排名模型。
    pub top_models: Vec<LeaderboardModel>,
    /// 处于 `stale` / `error` / `empty` 状态的来源列表。
    pub stale_sources: Vec<ManifestSource>,
    /// 本次快照的数据来源。
    pub origin: DataOrigin,
    /// 是否因远端不可达而展示过期本地缓存。
    pub using_stale_cache: bool,
    /// 若降级展示旧缓存或同步警告，记录可读失败原因。
    pub last_error: Option<String>,
}

/// 「能力 / 调用成本」折线图单个模型数据点。
#[derive(Debug, Clone, PartialEq)]
pub struct CostCapabilityPoint {
    /// 标准模型 ID。
    pub canonical_id: String,
    /// 展示名称。
    pub display_name: String,
    /// 厂商名。
    pub provider: String,
    /// 综合总榜名次（1..=50）。
    pub composite_rank: u32,
    /// 自研综合能力得分。
    pub composite_score: f64,
    /// 按当前输入/输出比例估算的每百万 token 美元成本。
    pub cost_usd_1m: f64,
    /// 原始输入单价（美元 / 百万 token）。
    pub input_usd_1m: f64,
    /// 原始输出单价（美元 / 百万 token）。
    pub output_usd_1m: f64,
    /// 输入价格来源。
    pub input_price_source: Option<String>,
    /// 输出价格来源。
    pub output_price_source: Option<String>,
    /// 是否位于 Pareto 最优选择线（无其他模型同时更便宜且得分更高）。
    pub is_frontier: bool,
}

/// 「能力 / 调用成本」折线图坐标轴边界。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartAxisBounds {
    /// 最大加权调用成本（美元 / 百万 token）。
    pub max_cost: f64,
    /// 纵轴最低分（按 10 向下取整并钳制到 `>= 0`）。
    pub min_score: f64,
    /// 纵轴最高分（按 10 向上取整并钳制到 `<= 100`）。
    pub max_score: f64,
}

/// 从全量模型列表中过滤出正式排名模型，按 `composite_rank` 升序截取前 `limit` 名。
pub fn top_ranked_models(models: &[LeaderboardModel], limit: usize) -> Vec<LeaderboardModel> {
    let mut ranked: Vec<LeaderboardModel> = models
        .iter()
        .filter(|m| m.composite_rank.is_some() && m.composite_score.is_some_and(f64::is_finite))
        .cloned()
        .collect();
    ranked.sort_by(|a, b| {
        a.composite_rank
            .unwrap_or(u32::MAX)
            .cmp(&b.composite_rank.unwrap_or(u32::MAX))
            .then_with(|| a.canonical_id.cmp(&b.canonical_id))
    });
    ranked.truncate(limit);
    ranked
}

/// 计算加权每百万 token 调用成本：`input_share * input + (1 - input_share) * output`。
#[inline]
pub fn weighted_cost(input_usd_1m: f64, output_usd_1m: f64, input_share: f64) -> f64 {
    let share = input_share.clamp(0.0, 1.0);
    share * input_usd_1m + (1.0 - share) * output_usd_1m
}

/// 构建具备完整输入/输出价格的成本-能力散点序列，并计算 Pareto 最优前沿线。
pub fn compute_cost_points(
    models: &[LeaderboardModel],
    input_share: f64,
) -> Vec<CostCapabilityPoint> {
    let mut points: Vec<CostCapabilityPoint> = models
        .iter()
        .filter_map(|m| {
            let rank = m.composite_rank?;
            let score = m.composite_score?;
            let inp = m.economics.input_usd_1m?;
            let out = m.economics.output_usd_1m?;
            if !score.is_finite() || !inp.is_finite() || !out.is_finite() || inp < 0.0 || out < 0.0
            {
                return None;
            }
            let cost = weighted_cost(inp, out, input_share);
            Some(CostCapabilityPoint {
                canonical_id: m.canonical_id.clone(),
                display_name: if m.display_name.trim().is_empty() {
                    m.canonical_id.clone()
                } else {
                    m.display_name.clone()
                },
                provider: m.provider.clone(),
                composite_rank: rank,
                composite_score: score,
                cost_usd_1m: cost,
                input_usd_1m: inp,
                output_usd_1m: out,
                input_price_source: m.economics.input_price_source.clone(),
                output_price_source: m.economics.output_price_source.clone(),
                is_frontier: false,
            })
        })
        .collect();

    points.sort_by(|a, b| {
        a.cost_usd_1m
            .total_cmp(&b.cost_usd_1m)
            .then_with(|| b.composite_score.total_cmp(&a.composite_score))
            .then_with(|| a.canonical_id.cmp(&b.canonical_id))
    });

    // 与 `ZhuYe-Pages/source/leaderboards/js/dashboard-math.js` 同口径：
    // 保留同等成本下并列最高分的模型，剔除被「更低成本或更高分」严格支配的点。
    let frontier_flags: Vec<bool> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            !points.iter().enumerate().any(|(j, other)| {
                j != i
                    && other.cost_usd_1m <= p.cost_usd_1m
                    && other.composite_score >= p.composite_score
                    && (other.cost_usd_1m < p.cost_usd_1m
                        || other.composite_score > p.composite_score)
            })
        })
        .collect();

    for (pt, flag) in points.iter_mut().zip(frontier_flags) {
        pt.is_frontier = flag;
    }
    points
}

/// 根据成本-能力点集计算安全的横纵坐标轴边界（与 `dashboard.js` 保持一致）。
pub fn chart_bounds(points: &[CostCapabilityPoint]) -> ChartAxisBounds {
    if points.is_empty() {
        return ChartAxisBounds {
            max_cost: 1.0,
            min_score: 0.0,
            max_score: 100.0,
        };
    }
    let max_cost = points.iter().map(|p| p.cost_usd_1m).fold(0.0_f64, f64::max);
    let min_raw = points
        .iter()
        .map(|p| p.composite_score)
        .fold(f64::INFINITY, f64::min);
    let max_raw = points
        .iter()
        .map(|p| p.composite_score)
        .fold(f64::NEG_INFINITY, f64::max);

    let min_score = ((min_raw / 10.0).floor() * 10.0 - 10.0).max(0.0);
    let mut max_score = ((max_raw / 10.0).ceil() * 10.0 + 10.0).min(100.0);
    if max_score <= min_score || max_score.total_cmp(&min_score) == Ordering::Equal {
        max_score = (min_score + 1.0).min(100.0);
    }

    ChartAxisBounds {
        max_cost,
        min_score,
        max_score,
    }
}

/// 校验并反序列化远端或缓存中的 `unified_models.json` 原始字节载荷。
pub fn parse_unified_bytes(bytes: &[u8]) -> Result<UnifiedModelsPayload, String> {
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid unified_models JSON: {e}"))?;
    if !v.is_object() || !v.get("models").is_some_and(Value::is_array) {
        return Err("invalid unified_models schema: expected object with 'models' array".into());
    }
    serde_json::from_value(v).map_err(|e| format!("failed to decode unified_models payload: {e}"))
}

/// 校验并反序列化远端或缓存中的 `manifest.json` 原始字节载荷。
pub fn parse_manifest_bytes(bytes: &[u8]) -> Result<ManifestPayload, String> {
    let v: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid manifest JSON: {e}"))?;
    if !v.is_object() || !v.get("sources").is_some_and(Value::is_array) {
        return Err("invalid manifest schema: expected object with 'sources' array".into());
    }
    serde_json::from_value(v).map_err(|e| format!("failed to decode manifest payload: {e}"))
}

/// 将已解析的模型主载荷与可选来源健康清单合成为桌面消费的轻量榜单快照（截取前 50 名）。
pub fn build_snapshot(
    unified: &UnifiedModelsPayload,
    manifest: Option<&ManifestPayload>,
    fetched_at_unix: u64,
    origin: DataOrigin,
    using_stale_cache: bool,
    last_error: Option<String>,
) -> LeaderboardSnapshot {
    let top_models = top_ranked_models(&unified.models, DEFAULT_TOP_LIMIT);
    let ranked_count_actual = unified
        .models
        .iter()
        .filter(|m| m.composite_rank.is_some())
        .count();
    let ranked_total = unified.ranked_composite_count.max(ranked_count_actual);
    let model_total = unified.model_count.max(unified.models.len());

    let stale_sources = manifest
        .map(|m| {
            m.sources
                .iter()
                .filter(|s| matches!(s.status.as_str(), "stale" | "error" | "empty"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    LeaderboardSnapshot {
        generated_at: unified
            .generated_at
            .clone()
            .or_else(|| manifest.and_then(|m| m.generated_at.clone())),
        fetched_at_unix,
        ranked_total,
        model_total,
        top_models,
        stale_sources,
        origin,
        using_stale_cache,
        last_error,
    }
}
