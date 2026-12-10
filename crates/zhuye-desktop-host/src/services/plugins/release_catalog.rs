//! 上游 GitHub Release 官方独立二进制插件清单探测、校验和解析与版本状态比对。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, current_plugin_target_triple, github_latest_asset_url,
    github_release_asset_url, resolve_github_candidates_with_mode,
};
use crate::services::download::{build_download_client, fetch_text_with_failover};
use crate::state::MinimalAgent;

use super::load_plugin_manager;
use super::upstream_catalog::{UpstreamReleasePlugin, upstream_catalog};

/// 上游官方发布仓 Env 覆盖键。
pub const PLUGIN_REPO_ENV: &str = "ZHUYE_PLUGIN_REPO";
/// 上游官方发布 Tag Env 覆盖键。
pub const PLUGIN_TAG_ENV: &str = "ZHUYE_PLUGIN_TAG";
/// 默认上游官方 GitHub 仓库（回退值；默认从 `upstream_catalog().repo` 读取）。
pub const DEFAULT_PLUGIN_REPO: &str = "Asketisch/ZhuYe";
/// 与当前 submodule 对齐的兜底发布 tag（`releases/latest` 失败时回退）。
pub const PINNED_PLUGIN_RELEASE_TAG: &str = "v0.1.21";
/// 统一校验和清单文件名。
pub const SHA256SUMS_FILENAME: &str = "SHA256SUMS.txt";
const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;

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
    pub selected_asset: Option<String>,
    pub sha256: Option<String>,
    pub universal_asset: Option<String>,
    pub universal_sha256: Option<String>,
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
        )
    )
}

/// 解析官方 Release 资产文件名：`zhuye-plugin-<name>-<ver>-<triple>.<ext>`。
pub fn parse_plugin_asset_name(filename: &str) -> Option<(&str, &str, &str, &str)> {
    let rest = filename.strip_prefix("zhuye-plugin-")?;
    for spec in &upstream_catalog().binary_release {
        let prefix = format!("{}-", spec.name);
        if let Some(after_name) = rest.strip_prefix(&prefix) {
            let (stem, ext) = if let Some(s) = after_name.strip_suffix(".tar.gz") {
                (s, "tar.gz")
            } else if let Some(s) = after_name.strip_suffix(".zip") {
                (s, "zip")
            } else {
                continue;
            };
            let (ver, target) = stem.split_once('-')?;
            if ver.is_empty() || target.is_empty() {
                continue;
            }
            return Some((spec.name.as_str(), ver, target, ext));
        }
    }
    None
}

/// 解析标准 `SHA256SUMS.txt` 文本：返回 `(asset_filename, lowercase_hex_sha256)`。
pub fn parse_sha256sums(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((digest, file_part)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let hex = digest.trim().to_ascii_lowercase();
        if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let file = file_part.trim().trim_start_matches('*');
        if file.is_empty() || file.contains('/') || file.contains('\\') || file.contains("..") {
            continue;
        }
        map.insert(file.to_string(), hex);
    }
    map
}

/// 从远程（支持多路加速与单插件独立热修 `release_tag`）或回退本地 `catalog.toml` 构建官方插件目录快照。
pub async fn fetch_official_plugin_catalog(
    agent: &MinimalAgent,
    accel: &DownloadAccelerationOptions,
) -> OfficialPluginCatalogSnapshot {
    let specs = &upstream_catalog().binary_release;
    let (repo, explicit_tag) = effective_plugin_repo_and_tag();
    let triple = current_plugin_target_triple().map(str::to_string);

    let default_tag = explicit_tag.as_deref().unwrap_or("latest");
    let (resolved_tag, base_sums, resolved_mirror, remote_reachable, remote_error) =
        fetch_sha256sums_with_fallback(&repo, Some(default_tag).filter(|t| *t != "latest"), accel)
            .await;

    let mut sums_by_tag: HashMap<String, (String, HashMap<String, String>)> = HashMap::new();
    sums_by_tag.insert(
        default_tag.to_string(),
        (resolved_tag.clone(), base_sums.clone()),
    );
    if explicit_tag.is_none() {
        for spec in specs {
            if spec.release_tag != "latest" && !sums_by_tag.contains_key(&spec.release_tag) {
                let (tag_res, mut tag_sums, _, _, _) =
                    fetch_sha256sums_with_fallback(&repo, Some(&spec.release_tag), accel).await;
                if tag_sums.is_empty() {
                    tag_sums = fetch_single_plugin_sidecar_sums(
                        &repo,
                        &spec.release_tag,
                        spec,
                        triple.as_deref(),
                        accel,
                    )
                    .await;
                }
                sums_by_tag.insert(spec.release_tag.clone(), (tag_res, tag_sums));
            }
        }
    }

    type TargetExtAssets = HashMap<(String, String), (String, String)>;
    let mut assets_by_tag: HashMap<String, HashMap<String, (String, TargetExtAssets)>> =
        HashMap::new();
    for (req_tag, (_, sums)) in &sums_by_tag {
        let mut by_plugin: HashMap<String, (String, TargetExtAssets)> = HashMap::new();
        for (filename, sha) in sums {
            if let Some((name, ver, target, ext)) = parse_plugin_asset_name(filename) {
                let entry = by_plugin
                    .entry(name.to_string())
                    .or_insert_with(|| (ver.to_string(), HashMap::new()));
                entry.0 = ver.to_string();
                entry.1.insert(
                    (target.to_string(), ext.to_string()),
                    (filename.clone(), sha.clone()),
                );
            }
        }
        assets_by_tag.insert(req_tag.clone(), by_plugin);
    }

    let cfg = agent.cfg_snapshot();
    let enabled_set: std::collections::HashSet<String> = cfg
        .plugins
        .enabled_plugins
        .iter()
        .filter_map(|id| {
            zhuye_plugin::PluginId::parse_user_input(id)
                .ok()
                .map(|p| p.to_string())
        })
        .collect();
    let installed = load_plugin_manager()
        .map(|m| m.list_with_enabled(&enabled_set))
        .unwrap_or_default();

    let items = specs
        .iter()
        .map(|spec| {
            let lookup_tag = explicit_tag.as_deref().unwrap_or(spec.release_tag.as_str());
            let plugin_tag = sums_by_tag
                .get(lookup_tag)
                .map_or_else(|| resolved_tag.clone(), |(t, _)| t.clone());
            let (latest_version, assets) = assets_by_tag
                .get(lookup_tag)
                .and_then(|by_p| by_p.get(&spec.name))
                .map(|(v, m)| (v.clone(), Some(m)))
                .unwrap_or_else(|| (spec.fallback_version.clone(), None));

            let plat_supported = triple
                .as_deref()
                .is_some_and(|t| spec.targets.iter().any(|allowed| allowed == t));
            let selected = triple.as_deref().and_then(|t| {
                assets
                    .and_then(|m| {
                        m.get(&(t.to_string(), "tar.gz".to_string()))
                            .or_else(|| m.get(&(t.to_string(), "zip".to_string())))
                            .cloned()
                    })
                    .or_else(|| {
                        plat_supported.then(|| {
                            (
                                format!("zhuye-plugin-{}-{latest_version}-{t}.tar.gz", spec.name),
                                String::new(),
                            )
                        })
                    })
            });
            let (selected_asset, sha256) = match selected {
                Some((file, sha)) => (Some(file), (!sha.is_empty()).then_some(sha)),
                None => (None, None),
            };

            let universal = if spec.has_universal {
                Some(
                    assets
                        .and_then(|m| {
                            m.get(&("universal".to_string(), "tar.gz".to_string()))
                                .cloned()
                        })
                        .unwrap_or_else(|| {
                            (
                                format!(
                                    "zhuye-plugin-{}-{latest_version}-universal.tar.gz",
                                    spec.name
                                ),
                                String::new(),
                            )
                        }),
                )
            } else {
                None
            };
            let universal_asset = universal.as_ref().map(|(f, _)| f.clone());
            let universal_sha256 = universal.and_then(|(_, s)| (!s.is_empty()).then_some(s));

            let matched = installed
                .iter()
                .find(|(pid, _, _)| pid.as_str().split('@').next() == Some(spec.name.as_str()));
            let (installed_id, installed_version, installed_enabled) = match matched {
                Some((pid, entry, en)) => (
                    Some(pid.as_str().to_string()),
                    Some(entry.version.clone()),
                    *en,
                ),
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
                target_triple: triple.clone(),
                platform_supported: plat_supported,
                selected_asset,
                sha256,
                universal_asset,
                universal_sha256,
                requires_model: spec.requires_model,
            }
        })
        .collect();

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

async fn fetch_single_plugin_sidecar_sums(
    repo: &str,
    tag: &str,
    spec: &UpstreamReleasePlugin,
    triple: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> HashMap<String, String> {
    let Ok(client) = build_download_client() else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    let mut assets = Vec::new();
    if let Some(t) = triple {
        assets.push(format!(
            "zhuye-plugin-{}-{}-{t}.tar.gz",
            spec.name, spec.fallback_version
        ));
    }
    if spec.has_universal {
        assets.push(format!(
            "zhuye-plugin-{}-{}-universal.tar.gz",
            spec.name, spec.fallback_version
        ));
    }
    for asset in assets {
        let sidecar = format!("{asset}.sha256");
        let gh_url = github_release_asset_url(repo, tag, &sidecar);
        let cands = resolve_github_candidates_with_mode(&gh_url, &sidecar, None, accel);
        if let Ok((text, _)) = fetch_text_with_failover(&client, &cands, SHA256SUMS_MAX_BYTES).await
        {
            out.extend(parse_sha256sums(&text));
        }
    }
    out
}

async fn fetch_sha256sums_with_fallback(
    repo: &str,
    explicit_tag: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> (
    String,
    HashMap<String, String>,
    Option<String>,
    bool,
    Option<String>,
) {
    let client = match build_download_client() {
        Ok(c) => c,
        Err(e) => {
            return (
                explicit_tag
                    .unwrap_or(PINNED_PLUGIN_RELEASE_TAG)
                    .to_string(),
                HashMap::new(),
                None,
                false,
                Some(e),
            );
        }
    };

    let mut attempts: Vec<(String, String)> = Vec::new();
    if let Some(tag) = explicit_tag {
        attempts.push((
            tag.to_string(),
            github_release_asset_url(repo, tag, SHA256SUMS_FILENAME),
        ));
    } else {
        attempts.push((
            "latest".to_string(),
            github_latest_asset_url(repo, SHA256SUMS_FILENAME),
        ));
        attempts.push((
            PINNED_PLUGIN_RELEASE_TAG.to_string(),
            github_release_asset_url(repo, PINNED_PLUGIN_RELEASE_TAG, SHA256SUMS_FILENAME),
        ));
    }

    let mut errors = Vec::new();
    for (tag_label, gh_url) in attempts {
        let cands = resolve_github_candidates_with_mode(&gh_url, SHA256SUMS_FILENAME, None, accel);
        match fetch_text_with_failover(&client, &cands, SHA256SUMS_MAX_BYTES).await {
            Ok((text, mirror)) => {
                let parsed = parse_sha256sums(&text);
                if !parsed.is_empty() {
                    return (tag_label, parsed, Some(mirror), true, None);
                }
                errors.push(format!("{tag_label} ({mirror}) 返回空校验清单"));
            }
            Err(e) => errors.push(format!("{tag_label}: {e}")),
        }
    }

    (
        explicit_tag
            .unwrap_or(PINNED_PLUGIN_RELEASE_TAG)
            .to_string(),
        HashMap::new(),
        None,
        false,
        Some(errors.join("；")),
    )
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
mod tests {
    use super::*;

    #[test]
    fn parses_hyphenated_plugin_assets_and_sha256sums() {
        let sample = "\
8b1d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa111  zhuye-plugin-memory-distill-0.1.0-aarch64-apple-darwin.tar.gz\n\
9c2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa222  zhuye-plugin-computer-use-0.1.0-x86_64-pc-windows-msvc.zip\n\
1a2d5a84b76e9a4e154f93e50455cc7e6e4fd4c2f92aa6d5e677fcbfca7aa333  zhuye-plugin-git-tools-0.1.0-universal.tar.gz\n\
badline_ignore_me\n";
        let map = parse_sha256sums(sample);
        assert_eq!(map.len(), 3);
        assert_eq!(
            parse_plugin_asset_name(
                "zhuye-plugin-memory-distill-0.1.0-aarch64-apple-darwin.tar.gz"
            ),
            Some(("memory-distill", "0.1.0", "aarch64-apple-darwin", "tar.gz"))
        );
        assert_eq!(
            parse_plugin_asset_name("zhuye-plugin-computer-use-0.1.0-x86_64-pc-windows-msvc.zip"),
            Some(("computer-use", "0.1.0", "x86_64-pc-windows-msvc", "zip"))
        );
        assert_eq!(
            parse_plugin_asset_name("zhuye-plugin-git-tools-0.1.0-universal.tar.gz"),
            Some(("git-tools", "0.1.0", "universal", "tar.gz"))
        );
    }
}
