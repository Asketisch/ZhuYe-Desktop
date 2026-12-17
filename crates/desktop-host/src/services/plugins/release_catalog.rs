//! 上游 GitHub Release 官方独立二进制插件清单探测、校验和解析与版本状态比对。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::domain::download_mirrors::{DownloadAccelerationOptions, current_plugin_target_triple};
use crate::state::MinimalAgent;

use super::load_plugin_manager;
pub use super::release_checksums::{
    CATALOG_RELEASE_TAG, DEFAULT_PLUGIN_RELEASE_TAG, PLUGIN_INDEX_FILENAME, SHA256SUMS_FILENAME,
    parse_plugin_asset_name, parse_sha256sums,
};
use super::release_checksums::{
    TagSumsState, TargetExtAssets, apply_live_index_to_specs, fetch_plugins_index_with_fallback,
    fetch_sha256sums_with_fallback, fetch_single_plugin_sidecar_sums, group_assets_by_plugin,
};
use super::upstream_catalog::{
    DEFAULT_PLUGINS_GITHUB_REPO, UpstreamReleasePlugin, upstream_catalog,
};

/// 上游官方发布仓 Env 覆盖键。
pub const PLUGIN_REPO_ENV: &str = "ZHUYE_PLUGIN_REPO";
/// 上游官方发布 Tag Env 覆盖键。
pub const PLUGIN_TAG_ENV: &str = "ZHUYE_PLUGIN_TAG";
/// 默认官方插件仓库（回退值；默认从 `upstream_catalog().repo` 读取，即 `Asketisch/ZhuYe-Plugins`）。
pub const DEFAULT_PLUGIN_REPO: &str = DEFAULT_PLUGINS_GITHUB_REPO;

/// 单款官方 Release 二进制插件的展示与下载状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficialPluginEntry {
    pub name: String,
    pub description: String,
    pub capabilities: String,
    pub latest_version: String,
    pub release_tag: String,
    pub installed_id: Option<String>,
    pub installed_version: Option<String>,
    pub installed_enabled: bool,
    pub update_available: bool,
    pub target_triple: Option<String>,
    pub platform_supported: bool,
    /// `catalog.toml` 声明支持 current triple，但已拉取到的远端 `SHA256SUMS.txt` 尚无该平台构建包。
    pub missing_in_release: bool,
    /// 上游 `catalog.toml` 声明支持的目标 triple 列表。
    pub targets: Vec<String>,
    /// 本次实际从远端校验清单中解析出的已发布目标 triple 列表（离线时为空）。
    pub available_targets: Vec<String>,
    /// 当前选中资产的归档格式（如 `"zip"` 或 `"tar.gz"`）。
    pub archive_format: Option<String>,
    pub selected_asset: Option<String>,
    pub sha256: Option<String>,
    pub requires_model: bool,
}

/// 官方插件目录快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficialPluginCatalogSnapshot {
    pub repo: String,
    pub release_tag: String,
    pub resolved_mirror: Option<String>,
    pub remote_reachable: bool,
    pub remote_error: Option<String>,
    pub target_triple: Option<String>,
    pub items: Vec<OfficialPluginEntry>,
}

/// 返回生效的官方发布仓库名（优先 Env，否则读 `catalog.toml`）与可选显式 Tag。
pub fn effective_plugin_repo_and_tag() -> (String, Option<String>) {
    let default_repo = &upstream_catalog().repo;
    let repo = std::env::var(PLUGIN_REPO_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if default_repo.is_empty() {
                DEFAULT_PLUGIN_REPO.to_string()
            } else {
                default_repo.clone()
            }
        });
    let tag = std::env::var(PLUGIN_TAG_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    (repo, tag)
}

/// 判断目标 triple 是否有上游预编好的单平台二进制插件资产。
pub fn is_prebuilt_target_supported(triple: Option<&str>) -> bool {
    matches!(
        triple,
        Some(
            "aarch64-apple-darwin"
                | "x86_64-apple-darwin"
                | "x86_64-unknown-linux-gnu"
                | "aarch64-unknown-linux-gnu"
                | "x86_64-pc-windows-msvc"
                | "aarch64-pc-windows-msvc"
        )
    )
}

/// 计算指定插件在目标平台上的默认压缩包扩展名与文件名（Windows 且启用 `has_zip` 时优先 `.zip`）。
pub(crate) fn default_release_asset_name(
    spec: &UpstreamReleasePlugin,
    version: &str,
    triple: &str,
) -> String {
    let ext = if triple.contains("windows") && spec.has_zip {
        "zip"
    } else {
        "tar.gz"
    };
    format!("zhuye-plugin-{}-{version}-{triple}.{ext}", spec.name)
}

/// 从 `ZhuYe-Plugins`（优先在线 `catalog` `plugins-index.json` + 各插件独立 Tag，离线回退内嵌 `catalog.toml`）构建桌面可用插件目录。
pub async fn fetch_official_plugin_catalog(
    agent: &MinimalAgent,
    accel: &DownloadAccelerationOptions,
) -> OfficialPluginCatalogSnapshot {
    let mut specs = upstream_catalog().binary_release.clone();
    let (repo, explicit_tag) = effective_plugin_repo_and_tag();
    let triple = current_plugin_target_triple().map(str::to_string);

    let (mut resolved_tag, mut resolved_mirror, mut remote_reachable, mut remote_error) = (
        explicit_tag
            .clone()
            .unwrap_or_else(|| CATALOG_RELEASE_TAG.to_string()),
        None,
        false,
        None,
    );
    let mut sums_by_tag: HashMap<String, TagSumsState> = HashMap::new();

    if let Some(tag_val) = explicit_tag.as_deref() {
        let (r_tag, sums, mirror, ok, err) =
            fetch_sha256sums_with_fallback(&repo, Some(tag_val), accel).await;
        resolved_tag = r_tag.clone();
        resolved_mirror = mirror;
        remote_reachable = ok;
        remote_error = err;
        sums_by_tag.insert(
            tag_val.to_string(),
            TagSumsState {
                resolved_tag: r_tag,
                fetched: ok,
                by_plugin: group_assets_by_plugin(&sums),
            },
        );
    } else {
        let (index_opt, index_mirror, index_err) =
            fetch_plugins_index_with_fallback(&repo, accel).await;
        if let Some(index_doc) = index_opt {
            remote_reachable = true;
            resolved_mirror = index_mirror;
            apply_live_index_to_specs(&mut specs, &index_doc);
        } else {
            remote_error = index_err;
        }

        let mut unique_specs: Vec<UpstreamReleasePlugin> = Vec::new();
        let mut seen_tags: HashSet<String> = HashSet::new();
        for spec in &specs {
            if seen_tags.insert(spec.release_tag.clone()) {
                unique_specs.push(spec.clone());
            }
        }
        let mut join_set = JoinSet::new();
        for spec in unique_specs {
            let repo_c = repo.clone();
            let accel_c = accel.clone();
            let triple_c = triple.clone();
            join_set.spawn(async move {
                let (tag_res, mut tag_sums, mirror, tag_ok, tag_err) =
                    fetch_sha256sums_with_fallback(&repo_c, Some(&spec.release_tag), &accel_c)
                        .await;
                let mut sidecar_ok = false;
                if tag_sums.is_empty() {
                    let (sidecars, ok) = fetch_single_plugin_sidecar_sums(
                        &repo_c,
                        &spec.release_tag,
                        &spec,
                        triple_c.as_deref(),
                        &accel_c,
                    )
                    .await;
                    tag_sums = sidecars;
                    sidecar_ok = ok;
                }
                (
                    spec.release_tag,
                    tag_res,
                    tag_sums,
                    mirror,
                    tag_ok || sidecar_ok,
                    tag_err,
                )
            });
        }
        while let Some(res) = join_set.join_next().await {
            if let Ok((lookup_tag, tag_res, tag_sums, mirror, fetched, err)) = res {
                if fetched {
                    remote_reachable = true;
                    if resolved_mirror.is_none() {
                        resolved_mirror = mirror;
                    }
                    remote_error = None;
                } else if remote_error.is_none() {
                    remote_error = err;
                }
                sums_by_tag.insert(
                    lookup_tag,
                    TagSumsState {
                        resolved_tag: tag_res,
                        fetched,
                        by_plugin: group_assets_by_plugin(&tag_sums),
                    },
                );
            }
        }
    }

    let cfg = agent.cfg_snapshot();
    let enabled_set: HashSet<String> = cfg
        .plugins
        .enabled_plugins
        .iter()
        .filter_map(|id| {
            zhuye_plugin::PluginId::parse_user_input(id)
                .ok()
                .map(|p| p.to_string())
        })
        .collect();
    let installed: Vec<(String, String, bool)> = load_plugin_manager()
        .map(|m| {
            m.list_with_enabled(&enabled_set)
                .into_iter()
                .map(|(id, e, en)| (id.as_str().to_string(), e.version, en))
                .collect()
        })
        .unwrap_or_default();

    let items = assemble_official_entries(
        &specs,
        triple.as_deref(),
        explicit_tag.as_deref(),
        &resolved_tag,
        &sums_by_tag,
        &installed,
    );

    OfficialPluginCatalogSnapshot {
        repo,
        release_tag: resolved_tag,
        resolved_mirror,
        remote_reachable,
        remote_error,
        target_triple: triple,
        items,
    }
}

pub(crate) fn assemble_official_entries(
    specs: &[UpstreamReleasePlugin],
    triple: Option<&str>,
    explicit_tag: Option<&str>,
    default_resolved_tag: &str,
    sums_by_tag: &HashMap<String, TagSumsState>,
    installed: &[(String, String, bool)],
) -> Vec<OfficialPluginEntry> {
    specs
        .iter()
        .map(|spec| {
            let lookup_tag = explicit_tag.unwrap_or(spec.release_tag.as_str());
            let tag_state = sums_by_tag.get(lookup_tag);
            let plugin_tag = tag_state.map_or_else(
                || default_resolved_tag.to_string(),
                |s| s.resolved_tag.clone(),
            );
            let sums_fetched = tag_state.is_some_and(|s| s.fetched);
            let (latest_version, assets) = tag_state
                .and_then(|s| s.by_plugin.get(&spec.name))
                .map(|(v, m)| (v.clone(), Some(m)))
                .unwrap_or_else(|| (spec.fallback_version.clone(), None));
            let plat_supported = triple.is_some_and(|t| {
                is_prebuilt_target_supported(Some(t))
                    && (spec.targets.iter().any(|allowed| allowed == t)
                        || spec.targets.iter().any(|allowed| allowed == "any"))
            });
            let available_targets = collect_available_targets(assets, &spec.targets);
            let selected = select_target_asset(
                spec,
                &latest_version,
                triple,
                plat_supported,
                assets,
                sums_fetched,
            );
            let missing_in_release = plat_supported && sums_fetched && selected.is_none();
            let (selected_asset, sha256) = match selected {
                Some((file, sha)) => (Some(file), (!sha.is_empty()).then_some(sha)),
                None => (None, None),
            };
            let archive_format = selected_asset.as_deref().and_then(asset_format_label);
            let matched = installed
                .iter()
                .find(|(pid, _, _)| pid.split('@').next() == Some(spec.name.as_str()));
            let (installed_id, installed_version, installed_enabled) = match matched {
                Some((pid, ver, en)) => (Some(pid.clone()), Some(ver.clone()), *en),
                None => (None, None, false),
            };
            let update_available = installed_version
                .as_deref()
                .is_some_and(|cur| version_gt(&latest_version, cur));
            OfficialPluginEntry {
                name: spec.name.clone(),
                description: spec.summary.clone(),
                capabilities: spec.capabilities.clone(),
                latest_version,
                release_tag: plugin_tag,
                installed_id,
                installed_version,
                installed_enabled,
                update_available,
                target_triple: triple.map(str::to_string),
                platform_supported: plat_supported,
                missing_in_release,
                targets: spec.targets.clone(),
                available_targets,
                archive_format,
                selected_asset,
                sha256,
                requires_model: spec.requires_model,
            }
        })
        .collect()
}

fn select_target_asset(
    spec: &UpstreamReleasePlugin,
    latest_version: &str,
    triple: Option<&str>,
    plat_supported: bool,
    assets: Option<&TargetExtAssets>,
    sums_fetched: bool,
) -> Option<(String, String)> {
    let t = triple?;
    if !plat_supported {
        return None;
    }
    let exts = if t.contains("windows") && spec.has_zip {
        ["zip", "tar.gz"]
    } else {
        ["tar.gz", "zip"]
    };
    if sums_fetched {
        let map = assets?;
        return exts
            .iter()
            .find_map(|ext| map.get(&(t.to_string(), (*ext).to_string())).cloned())
            .or_else(|| {
                spec.targets.iter().any(|a| a == "any").then(|| {
                    exts.iter()
                        .find_map(|ext| map.get(&("any".to_string(), (*ext).to_string())).cloned())
                })?
            });
    }
    // 离线或拉取校验清单失败时，仅推导常规候选包名；真实安装阶段仍强制校验和。
    Some((
        default_release_asset_name(spec, latest_version, t),
        String::new(),
    ))
}

fn collect_available_targets(
    assets: Option<&TargetExtAssets>,
    declared_targets: &[String],
) -> Vec<String> {
    let Some(map) = assets else {
        return Vec::new();
    };
    let present: HashSet<&str> = map.keys().map(|(t, _)| t.as_str()).collect();
    let mut out: Vec<String> = declared_targets
        .iter()
        .filter(|t| present.contains(t.as_str()))
        .cloned()
        .collect();
    let mut extras: Vec<String> = present
        .into_iter()
        .filter(|t| !declared_targets.iter().any(|d| d == t))
        .map(str::to_string)
        .collect();
    extras.sort();
    out.extend(extras);
    out
}

fn asset_format_label(filename: &str) -> Option<String> {
    if filename.ends_with(".zip") {
        Some("zip".to_string())
    } else if filename.ends_with(".tar.gz") {
        Some("tar.gz".to_string())
    } else {
        None
    }
}

pub(crate) fn find_spec(name: &str) -> Option<&'static UpstreamReleasePlugin> {
    upstream_catalog()
        .binary_release
        .iter()
        .find(|s| s.name == name)
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v')
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

#[cfg(test)]
#[path = "release_catalog_tests.rs"]
mod tests;
