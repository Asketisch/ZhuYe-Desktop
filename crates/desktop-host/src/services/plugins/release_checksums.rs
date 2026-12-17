//! 官方二进制插件发布校验清单（`SHA256SUMS.txt` / `.sha256`）与 `catalog` 在线索引拉取。

use std::collections::HashMap;

use serde::Deserialize;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_candidates_with_mode,
};
use crate::services::download::{build_download_client, fetch_text_with_failover};

use super::upstream_catalog::UpstreamReleasePlugin;

/// 默认追踪的官方插件发布通道（向后兼容单 tag 测试与手动覆写）。
pub const DEFAULT_PLUGIN_RELEASE_TAG: &str = "latest";
/// `ZhuYe-Plugins` 浮动索引 Release Tag，承载全量 `plugins-index.json`。
pub const CATALOG_RELEASE_TAG: &str = "catalog";
/// `ZhuYe-Plugins` 机器可读索引清单文件名。
pub const PLUGIN_INDEX_FILENAME: &str = "plugins-index.json";
/// 统一校验和清单文件名。
pub const SHA256SUMS_FILENAME: &str = "SHA256SUMS.txt";
pub(crate) const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;

const KNOWN_ASSET_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "any",
];

/// 来自 `ZhuYe-Plugins` `catalog` Release 的 `plugins-index.json` 文档。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PluginsIndexDocument {
    #[serde(default)]
    pub plugins: Vec<PluginsIndexEntry>,
}

/// 单条插件发布索引元数据。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PluginsIndexEntry {
    pub dir: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub release_tag: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub has_zip: bool,
    #[serde(default)]
    pub requires_model: bool,
    #[serde(default)]
    pub short_zh: String,
    #[serde(default)]
    pub summary_zh: String,
}

/// 按目标 `(target, ext)` 映射 `(filename, sha256)`。
pub(crate) type TargetExtAssets = HashMap<(String, String), (String, String)>;

/// 单次校验清单拉取解析结果。
pub(crate) struct TagSumsState {
    pub resolved_tag: String,
    pub fetched: bool,
    pub by_plugin: HashMap<String, (String, TargetExtAssets)>,
}

/// 解析官方 Release 资产文件名：`zhuye-plugin-<name>-<ver>-<triple>.<ext>`（支持 `any`，拒绝旧 `-universal`）。
pub fn parse_plugin_asset_name(filename: &str) -> Option<(&str, &str, &str, &str)> {
    let rest = filename.strip_prefix("zhuye-plugin-")?;
    let (stem, ext) = if let Some(s) = rest.strip_suffix(".tar.gz") {
        (s, "tar.gz")
    } else {
        (rest.strip_suffix(".zip")?, "zip")
    };
    let (name_and_ver, target) = KNOWN_ASSET_TARGETS.iter().find_map(|triple| {
        let prefix = stem.strip_suffix(triple)?.strip_suffix('-')?;
        Some((prefix, *triple))
    })?;
    let bytes = name_and_ver.as_bytes();
    let split_idx = (1..bytes.len().saturating_sub(1))
        .find(|&i| bytes[i] == b'-' && bytes[i + 1].is_ascii_digit())?;
    let (name, ver) = (&name_and_ver[..split_idx], &name_and_ver[split_idx + 1..]);
    if name.is_empty() || ver.is_empty() {
        return None;
    }
    Some((name, ver, target, ext))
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

pub(crate) fn group_assets_by_plugin(
    sums: &HashMap<String, String>,
) -> HashMap<String, (String, TargetExtAssets)> {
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
    by_plugin
}

/// 从 `ZhuYe-Plugins` 浮动 `catalog` Release 拉取 `plugins-index.json`（失败时返回错误供调用方回退）。
pub(crate) async fn fetch_plugins_index_with_fallback(
    repo: &str,
    accel: &DownloadAccelerationOptions,
) -> (Option<PluginsIndexDocument>, Option<String>, Option<String>) {
    let client = match build_download_client() {
        Ok(c) => c,
        Err(e) => return (None, None, Some(e)),
    };
    let gh_url = github_release_asset_url(repo, CATALOG_RELEASE_TAG, PLUGIN_INDEX_FILENAME);
    let cands = resolve_github_candidates_with_mode(
        &gh_url,
        PLUGIN_INDEX_FILENAME,
        Some(PLUGIN_INDEX_FILENAME),
        accel,
    );
    match fetch_text_with_failover(&client, &cands, SHA256SUMS_MAX_BYTES).await {
        Ok((text, mirror)) => match serde_json::from_str::<PluginsIndexDocument>(&text) {
            Ok(doc) => (Some(doc), Some(mirror), None),
            Err(e) => (
                None,
                Some(mirror),
                Some(format!("解析 {PLUGIN_INDEX_FILENAME} 失败: {e}")),
            ),
        },
        Err(e) => (None, None, Some(e)),
    }
}

/// 在线查询 `plugins-index.json` 中单款插件的最新发布信息与独立 `release_tag`。
pub(crate) async fn resolve_live_plugin_entry(
    repo: &str,
    plugin_name: &str,
    accel: &DownloadAccelerationOptions,
) -> Option<(String, String, Vec<String>, Vec<String>, bool, bool, String)> {
    let (doc, _, _) = fetch_plugins_index_with_fallback(repo, accel).await;
    let entry = doc?
        .plugins
        .into_iter()
        .find(|e| e.name == plugin_name || e.dir == plugin_name)?;
    let tag_fallback = format!("{}-v{}", entry.dir, entry.version);
    let release_tag = entry
        .release_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(tag_fallback);
    Some((
        entry.version,
        release_tag,
        entry.hosts,
        entry.targets,
        entry.has_zip,
        entry.requires_model,
        entry.short_zh,
    ))
}

/// 将在线 `plugins-index.json` 条目合并到本地内嵌规格列表，并严格过滤 `hosts` 不含 `"desktop"` 的插件。
pub(crate) fn apply_live_index_to_specs(
    specs: &mut Vec<UpstreamReleasePlugin>,
    doc: &PluginsIndexDocument,
) {
    use super::upstream_catalog::{capabilities_summary, hosts_allow_desktop};
    for entry in &doc.plugins {
        if entry.dir == "remote-connect" || entry.dir == "code-search" {
            continue;
        }
        let hosts = if entry.hosts.is_empty() {
            vec!["cli".to_string(), "desktop".to_string()]
        } else {
            entry.hosts.clone()
        };
        let release_tag = entry
            .release_tag
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}-v{}", entry.dir, entry.version));
        let raw_summary = if !entry.short_zh.trim().is_empty() {
            entry.short_zh.trim()
        } else {
            entry.summary_zh.trim()
        };
        if let Some(existing) = specs.iter_mut().find(|s| s.name == entry.name) {
            existing.fallback_version = entry.version.clone();
            existing.release_tag = release_tag;
            if !entry.targets.is_empty() {
                existing.targets = entry.targets.clone();
            }
            existing.has_zip = entry.has_zip;
            existing.requires_model = entry.requires_model;
            existing.hosts = hosts;
            if !raw_summary.is_empty() {
                existing.summary = raw_summary.replace("**", "");
            }
        } else if entry.kind == "binary-release" && hosts_allow_desktop(&hosts) {
            specs.push(UpstreamReleasePlugin {
                name: entry.name.clone(),
                fallback_version: entry.version.clone(),
                release_tag,
                summary: raw_summary.replace("**", ""),
                capabilities: capabilities_summary(&entry.dir),
                hosts,
                targets: entry.targets.clone(),
                has_zip: entry.has_zip,
                requires_model: entry.requires_model,
            });
        }
    }
    specs.retain(|s| hosts_allow_desktop(&s.hosts));
}

pub(crate) async fn fetch_single_plugin_sidecar_sums(
    repo: &str,
    tag: &str,
    spec: &UpstreamReleasePlugin,
    triple: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> (HashMap<String, String>, bool) {
    let Ok(client) = build_download_client() else {
        return (HashMap::new(), false);
    };
    let mut out = HashMap::new();
    let mut any_fetched = false;
    let mut candidates = Vec::new();
    let resolved_target = if spec.targets.iter().any(|t| t == "any") {
        Some("any")
    } else {
        triple
    };
    if let Some(t) = resolved_target {
        if (t.contains("windows") || t == "any") && spec.has_zip {
            candidates.push(format!(
                "zhuye-plugin-{}-{}-{t}.zip",
                spec.name, spec.fallback_version
            ));
        }
        candidates.push(format!(
            "zhuye-plugin-{}-{}-{t}.tar.gz",
            spec.name, spec.fallback_version
        ));
    }
    for asset in candidates {
        let sidecar = format!("{asset}.sha256");
        let gh_url = github_release_asset_url(repo, tag, &sidecar);
        let cands = resolve_github_candidates_with_mode(&gh_url, &sidecar, None, accel);
        if let Ok((text, _)) = fetch_text_with_failover(&client, &cands, SHA256SUMS_MAX_BYTES).await
        {
            any_fetched = true;
            out.extend(parse_sha256sums(&text));
        }
    }
    (out, any_fetched)
}

pub(crate) async fn fetch_sha256sums_with_fallback(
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
    let tag_label = explicit_tag
        .unwrap_or(DEFAULT_PLUGIN_RELEASE_TAG)
        .to_string();
    let client = match build_download_client() {
        Ok(c) => c,
        Err(e) => return (tag_label, HashMap::new(), None, false, Some(e)),
    };
    let gh_url = match explicit_tag {
        Some(tag) => github_release_asset_url(repo, tag, SHA256SUMS_FILENAME),
        None => github_latest_asset_url(repo, SHA256SUMS_FILENAME),
    };
    let cands = resolve_github_candidates_with_mode(&gh_url, SHA256SUMS_FILENAME, None, accel);
    match fetch_text_with_failover(&client, &cands, SHA256SUMS_MAX_BYTES).await {
        Ok((text, mirror)) => {
            let parsed = parse_sha256sums(&text);
            if !parsed.is_empty() {
                (tag_label, parsed, Some(mirror), true, None)
            } else {
                (
                    tag_label.clone(),
                    HashMap::new(),
                    Some(mirror.clone()),
                    true,
                    Some(format!("{tag_label} ({mirror}) 返回空校验清单")),
                )
            }
        }
        Err(e) => (tag_label, HashMap::new(), None, false, Some(e)),
    }
}
