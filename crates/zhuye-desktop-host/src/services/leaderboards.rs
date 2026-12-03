//! 模型榜单远程拉取与本地缓存宿主服务（镜像 `ZhuYe-Pages` + `LLMLeaderboards` 数据方案）。
//!
//! 请求策略：
//! 1. 与 `ZhuYe-Pages/source/leaderboards/js/data.js` 一致，优先走 `gh-proxy.com` 代理拉取
//!    `Asketisch/LLMLeaderboards` `main` 分支静态 JSON，失败或响应结构非法时回退 GitHub 原始地址；
//! 2. 成功拉取后原子缓存至 `~/.zhuye/cache/leaderboards/`（TTL 默认 6 小时），
//!    启动时优先命中本地缓存，远端全部不可达时降级展示过期缓存。

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::domain::leaderboards::{
    ChartAxisBounds, CostCapabilityPoint, DEFAULT_TOP_LIMIT, DataOrigin, LeaderboardEconomics,
    LeaderboardMethodology, LeaderboardModel, LeaderboardSnapshot, ManifestPayload, ManifestSource,
    UnifiedModelsPayload, chart_bounds, compute_cost_points, top_ranked_models, weighted_cost,
};
use crate::error::{HostError, HostResult};

/// GitHub 原始数据根地址（`LLMLeaderboards` Action 每日产出的静态 API）。
pub const DEFAULT_RAW_BASE: &str =
    "https://raw.githubusercontent.com/Asketisch/LLMLeaderboards/main/data";
/// 优先使用的 GitHub Raw 加速代理前缀（仅用于公开只读数据，绝不附带任何凭据）。
pub const DEFAULT_PROXY_PREFIX: &str = "https://gh-proxy.com/";
/// 综合能力与经济性主数据相对路径。
pub const UNIFIED_MODELS_PATH: &str = "/api/v1/unified_models.json";
/// 上游来源健康清单相对路径。
pub const MANIFEST_PATH: &str = "/api/v1/manifest.json";
/// 本地磁盘缓存有效时长（6 小时）。
pub const DEFAULT_CACHE_TTL_SECS: u64 = 6 * 3600;

const CACHE_SUBDIR: &[&str] = &["cache", "leaderboards"];
const UNIFIED_FILE: &str = "unified_models.json";
const MANIFEST_FILE: &str = "manifest.json";
const META_FILE: &str = "meta.json";
const REQUEST_TIMEOUT_SECS: u64 = 8;
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

/// 榜单拉取端点配置（支持测试注入本地 `wiremock` 地址）。
#[derive(Debug, Clone)]
pub struct LeaderboardEndpointConfig {
    /// 可选加速代理前缀（如 `https://gh-proxy.com/`）。
    pub proxy_prefix: Option<String>,
    /// 原始数据根 URL（不含尾部斜杠）。
    pub raw_base: String,
    /// 单次 HTTP 请求超时时间。
    pub timeout: Duration,
}

impl Default for LeaderboardEndpointConfig {
    fn default() -> Self {
        Self {
            proxy_prefix: Some(DEFAULT_PROXY_PREFIX.to_string()),
            raw_base: DEFAULT_RAW_BASE.to_string(),
            timeout: Duration::from_secs(REQUEST_TIMEOUT_SECS),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheMeta {
    fetched_at_unix: u64,
    origin: DataOrigin,
}

/// 返回本地榜单缓存目录（`~/.zhuye/cache/leaderboards`，遵循 `$ZHUYE_HOME` 隔离口径）。
pub fn default_cache_dir() -> Option<PathBuf> {
    zhuye_config::paths::data_path(CACHE_SUBDIR)
}

/// 仅从本地磁盘读取缓存快照（零网络请求），返回 `(快照, 是否已超过 TTL)`。
pub fn load_cached_snapshot(
    cache_dir: Option<&Path>,
    ttl_secs: u64,
) -> Option<(LeaderboardSnapshot, bool)> {
    let dir = cache_dir?;
    let unified_bytes = std::fs::read(dir.join(UNIFIED_FILE)).ok()?;
    let unified = parse_unified_bytes(&unified_bytes).ok()?;
    let manifest = std::fs::read(dir.join(MANIFEST_FILE))
        .ok()
        .and_then(|b| parse_manifest_bytes(&b).ok());

    let meta = std::fs::read(dir.join(META_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<CacheMeta>(&b).ok());
    let fetched_at_unix = meta
        .as_ref()
        .map(|m| m.fetched_at_unix)
        .unwrap_or_else(|| file_mtime_unix(&dir.join(UNIFIED_FILE)));
    let now = now_unix_secs();
    let is_stale = now.saturating_sub(fetched_at_unix) >= ttl_secs;

    let snap = build_snapshot(
        &unified,
        manifest.as_ref(),
        fetched_at_unix,
        DataOrigin::DiskCache,
        is_stale,
        None,
    );
    Some((snap, is_stale))
}

/// 获取模型榜单快照（默认前 50 名）：命中未过期缓存直接返回，否则按代理优先、直连回退刷新并更新缓存。
pub async fn get_leaderboards_snapshot(force_refresh: bool) -> HostResult<LeaderboardSnapshot> {
    let cfg = LeaderboardEndpointConfig::default();
    let cache_dir = default_cache_dir();
    get_leaderboards_snapshot_with(
        &cfg,
        cache_dir.as_deref(),
        DEFAULT_CACHE_TTL_SECS,
        force_refresh,
    )
    .await
}

/// 可注入端点与缓存目录的拉取实现（供集成测试覆盖镜像回退、TTL 与离线降级）。
pub async fn get_leaderboards_snapshot_with(
    cfg: &LeaderboardEndpointConfig,
    cache_dir: Option<&Path>,
    ttl_secs: u64,
    force_refresh: bool,
) -> HostResult<LeaderboardSnapshot> {
    let cached = load_cached_snapshot(cache_dir, ttl_secs);
    if !force_refresh && let Some((snap, false)) = cached.as_ref() {
        return Ok(snap.clone());
    }

    let client = reqwest::Client::builder()
        .timeout(cfg.timeout)
        .user_agent("ZhuYe-Desktop")
        .build()
        .map_err(|e| HostError {
            msg: format!("http client init failed: {e}"),
        })?;

    match fetch_remote_pair(&client, cfg).await {
        Ok((unified_bytes, unified, manifest_bytes, manifest, origin)) => {
            let now = now_unix_secs();
            if let Some(dir) = cache_dir
                && let Err(err) =
                    persist_cache(dir, &unified_bytes, manifest_bytes.as_deref(), now, origin)
            {
                tracing::warn!(error = %err, "写入模型榜单本地缓存失败");
            }
            Ok(build_snapshot(
                &unified,
                manifest.as_ref(),
                now,
                origin,
                false,
                None,
            ))
        }
        Err(err) => {
            if let Some((mut stale_snap, _)) = cached {
                stale_snap.origin = DataOrigin::DiskCache;
                stale_snap.using_stale_cache = true;
                stale_snap.last_error = Some(err.msg);
                return Ok(stale_snap);
            }
            Err(err)
        }
    }
}

async fn fetch_remote_pair(
    client: &reqwest::Client,
    cfg: &LeaderboardEndpointConfig,
) -> HostResult<(
    Vec<u8>,
    UnifiedModelsPayload,
    Option<Vec<u8>>,
    Option<ManifestPayload>,
    DataOrigin,
)> {
    let (unified_bytes, origin) = fetch_with_fallback(client, cfg, UNIFIED_MODELS_PATH, |bytes| {
        parse_unified_bytes(bytes).map(|_| ())
    })
    .await?;
    let unified = parse_unified_bytes(&unified_bytes)?;

    // 与 `ZhuYe-Pages` 相同：manifest 失败不阻断主榜单展示，降级为无来源状态提示。
    let (manifest_bytes, manifest) =
        match fetch_with_fallback(client, cfg, MANIFEST_PATH, |bytes| {
            parse_manifest_bytes(bytes).map(|_| ())
        })
        .await
        {
            Ok((bytes, _)) => match parse_manifest_bytes(&bytes) {
                Ok(parsed) => (Some(bytes), Some(parsed)),
                Err(_) => (None, None),
            },
            Err(err) => {
                tracing::debug!(error = %err.msg, "拉取 manifest.json 失败，将省略来源状态提示");
                (None, None)
            }
        };

    Ok((unified_bytes, unified, manifest_bytes, manifest, origin))
}

async fn fetch_with_fallback<F>(
    client: &reqwest::Client,
    cfg: &LeaderboardEndpointConfig,
    rel_path: &str,
    validate: F,
) -> HostResult<(Vec<u8>, DataOrigin)>
where
    F: Fn(&[u8]) -> HostResult<()>,
{
    let candidates = build_candidate_urls(cfg, rel_path);
    let mut last_err = HostError {
        msg: "no leaderboard endpoints configured".into(),
    };

    for (origin, url) in candidates {
        match fetch_single(client, &url).await {
            Ok(bytes) => match validate(&bytes) {
                Ok(()) => return Ok((bytes, origin)),
                Err(err) => {
                    tracing::warn!(url = %url, error = %err.msg, "榜单数据格式校验未通过，尝试下一通道");
                    last_err = err;
                }
            },
            Err(err) => {
                tracing::warn!(url = %url, error = %err.msg, "榜单数据拉取失败，尝试下一通道");
                last_err = err;
            }
        }
    }
    Err(last_err)
}

async fn fetch_single(client: &reqwest::Client, url: &str) -> HostResult<Vec<u8>> {
    let resp = client
        .get(url)
        .header("Cache-Control", "no-cache")
        .send()
        .await
        .map_err(|e| HostError {
            msg: format!("request {url} failed: {e}"),
        })?;
    if !resp.status().is_success() {
        return Err(HostError {
            msg: format!("HTTP {} from {url}", resp.status()),
        });
    }
    read_bounded_body(resp, MAX_RESPONSE_BYTES).await
}

async fn read_bounded_body(resp: reqwest::Response, limit: u64) -> HostResult<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| HostError {
            msg: format!("failed to read response body: {e}"),
        })?;
        bytes.extend_from_slice(&chunk);
        if bytes.len() as u64 > limit {
            return Err(HostError {
                msg: format!("leaderboard payload exceeds {limit} byte limit"),
            });
        }
    }
    Ok(bytes)
}

fn build_candidate_urls(
    cfg: &LeaderboardEndpointConfig,
    rel_path: &str,
) -> Vec<(DataOrigin, String)> {
    let base = cfg.raw_base.trim_end_matches('/');
    let rel = if rel_path.starts_with('/') {
        rel_path.to_string()
    } else {
        format!("/{rel_path}")
    };
    let raw_url = format!("{base}{rel}");
    let mut out = Vec::with_capacity(2);
    if let Some(proxy) = cfg
        .proxy_prefix
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let normalized_proxy = if proxy.ends_with('/') {
            proxy.to_string()
        } else {
            format!("{proxy}/")
        };
        out.push((
            DataOrigin::RemoteProxy,
            format!("{normalized_proxy}{raw_url}"),
        ));
    }
    out.push((DataOrigin::RemoteDirect, raw_url));
    out
}

fn parse_unified_bytes(bytes: &[u8]) -> HostResult<UnifiedModelsPayload> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| HostError {
        msg: format!("invalid unified_models JSON: {e}"),
    })?;
    if !v.is_object() || !v.get("models").is_some_and(Value::is_array) {
        return Err(HostError {
            msg: "invalid unified_models schema: expected object with 'models' array".into(),
        });
    }
    serde_json::from_value(v).map_err(|e| HostError {
        msg: format!("failed to decode unified_models payload: {e}"),
    })
}

fn parse_manifest_bytes(bytes: &[u8]) -> HostResult<ManifestPayload> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| HostError {
        msg: format!("invalid manifest JSON: {e}"),
    })?;
    if !v.is_object() || !v.get("sources").is_some_and(Value::is_array) {
        return Err(HostError {
            msg: "invalid manifest schema: expected object with 'sources' array".into(),
        });
    }
    serde_json::from_value(v).map_err(|e| HostError {
        msg: format!("failed to decode manifest payload: {e}"),
    })
}

fn persist_cache(
    dir: &Path,
    unified_bytes: &[u8],
    manifest_bytes: Option<&[u8]>,
    fetched_at_unix: u64,
    origin: DataOrigin,
) -> HostResult<()> {
    std::fs::create_dir_all(dir)?;
    crate::persistence::write_atomic(&dir.join(UNIFIED_FILE), unified_bytes)?;
    if let Some(mb) = manifest_bytes {
        crate::persistence::write_atomic(&dir.join(MANIFEST_FILE), mb)?;
    }
    let meta = CacheMeta {
        fetched_at_unix,
        origin,
    };
    let meta_bytes = serde_json::to_vec_pretty(&meta).map_err(|e| HostError {
        msg: format!("serialize leaderboard cache meta: {e}"),
    })?;
    crate::persistence::write_atomic(&dir.join(META_FILE), &meta_bytes)?;
    Ok(())
}

fn build_snapshot(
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

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn file_mtime_unix(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
