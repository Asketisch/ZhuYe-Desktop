//! 官方二进制插件发布校验清单（`SHA256SUMS.txt` 与单包 `.sha256`）拉取与资产文件名解析。

use std::collections::HashMap;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_candidates_with_mode,
};
use crate::services::download::{build_download_client, fetch_text_with_failover};

use super::upstream_catalog::{UpstreamReleasePlugin, upstream_catalog};

/// 默认追踪的官方插件发布通道（跟随最新上游 Release）。
pub const DEFAULT_PLUGIN_RELEASE_TAG: &str = "latest";
/// 统一校验和清单文件名。
pub const SHA256SUMS_FILENAME: &str = "SHA256SUMS.txt";
pub(crate) const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;

/// 按目标 `(target, ext)` 映射 `(filename, sha256)`。
pub(crate) type TargetExtAssets = HashMap<(String, String), (String, String)>;

/// 单次校验清单拉取解析结果。
pub(crate) struct TagSumsState {
    pub resolved_tag: String,
    pub fetched: bool,
    pub by_plugin: HashMap<String, (String, TargetExtAssets)>,
}

/// 解析官方 Release 资产文件名：`zhuye-plugin-<name>-<ver>-<triple>.<ext>`（拒绝旧 `-universal`）。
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
            if ver.is_empty() || target.is_empty() || !target.contains('-') {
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
    if let Some(t) = triple {
        if t.contains("windows") && spec.has_zip {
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
