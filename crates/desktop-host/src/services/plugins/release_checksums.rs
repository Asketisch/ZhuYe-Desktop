//! 官方二进制插件发布索引（`plugins-index.json`）与校验清单（`SHA256SUMS.txt` / `.sha256`）拉取与解析。

use std::collections::HashMap;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_candidates_with_mode,
};
use crate::services::download::{build_download_client, fetch_text_with_failover};

use super::upstream_catalog::{
    DEFAULT_CATALOG_RELEASE_TAG, PLUGINS_INDEX_FILENAME, SUPPORTED_PLUGIN_TARGETS,
    UpstreamCatalogSnapshot, UpstreamReleasePlugin, curated_offline_catalog, load_cached_catalog,
    parse_plugins_index_json, save_catalog_cache,
};

/// Catalog Release Tag 覆盖环境变量。
pub const PLUGIN_CATALOG_TAG_ENV: &str = "ZHUYE_PLUGIN_CATALOG_TAG";
/// 默认追踪的官方插件发布通道。
pub const DEFAULT_PLUGIN_RELEASE_TAG: &str = "latest";
/// 统一校验和清单文件名。
pub const SHA256SUMS_FILENAME: &str = "SHA256SUMS.txt";
pub(crate) const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;
pub(crate) const CATALOG_INDEX_MAX_BYTES: usize = 2 * 1024 * 1024;
/// 开发调试时显式允许跳过 `plugins-index.json` 校验和核验的环境变量。
pub const ALLOW_UNSIGNED_INDEX_ENV: &str = "ZHUYE_ALLOW_UNSIGNED_INDEX";

/// 仅在 debug / test 构建且显式设置 `ZHUYE_ALLOW_UNSIGNED_INDEX=1` 时放行未签名索引绕过。
pub(super) fn allow_unsigned_index() -> bool {
    let enabled = cfg!(any(debug_assertions, test))
        && std::env::var_os(ALLOW_UNSIGNED_INDEX_ENV).is_some_and(|v| v == "1");
    if enabled {
        tracing::warn!(
            env = ALLOW_UNSIGNED_INDEX_ENV,
            "已显式启用未签名插件索引逃生口（仅限 debug/test 构建）"
        );
    }
    enabled
}

/// 校验 GitHub `owner/repo` 格式，防止 URL 路径注入或穿越。
pub(super) fn is_safe_github_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok_seg = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    ok_seg(owner) && ok_seg(name)
}

/// 校验单个 Release tag（不含路径分隔符、查询串或穿越片段）。
pub(super) fn is_safe_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 128
        && tag != "."
        && tag != ".."
        && !tag.contains("..")
        && !tag.contains(['/', '\\', '?', '#', '%', '\0'])
        && !tag.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 校验归档文件名（单一文件名，无路径/查询/控制字符）。
pub(super) fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains("..")
        && !name.contains(['/', '\\', '?', '#', '%', '\0'])
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 校验 Git 分支/标签引用（允许单层 `/` 但拦截 `..`、反斜杠、查询与控制字符）。
pub(super) fn is_safe_git_ref(git_ref: &str) -> bool {
    !git_ref.is_empty()
        && !git_ref.starts_with('/')
        && !git_ref.contains("..")
        && !git_ref.contains(['\\', '?', '#', '%', '\0'])
        && !git_ref.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// 按目标 `(target, ext)` 映射 `(filename, sha256)`。
pub(crate) type TargetExtAssets = HashMap<(String, String), (String, String)>;

/// 单次校验清单拉取解析结果。
pub(crate) struct TagSumsState {
    pub resolved_tag: String,
    pub fetched: bool,
    pub by_plugin: HashMap<String, (String, TargetExtAssets)>,
}

/// 通用解析官方 Release 资产文件名：`zhuye-plugin-<name>-<ver>-<triple>.<ext>`（拒绝旧 `-universal`）。
///
/// 不依赖写死的本地插件名列表，可自动识别从 `plugins-index.json` 动态发现的新插件资产。
pub fn parse_plugin_asset_name(filename: &str) -> Option<(&str, &str, &str, &str)> {
    let rest = filename.strip_prefix("zhuye-plugin-")?;
    let (stem, ext) = if let Some(s) = rest.strip_suffix(".tar.gz") {
        (s, "tar.gz")
    } else {
        (rest.strip_suffix(".zip")?, "zip")
    };
    let target = SUPPORTED_PLUGIN_TARGETS.iter().copied().find(|t| {
        stem.len() > t.len() + 1
            && stem.ends_with(t)
            && stem.as_bytes()[stem.len() - t.len() - 1] == b'-'
    })?;
    let name_and_ver = &stem[..stem.len() - target.len() - 1];
    let bytes = name_and_ver.as_bytes();
    // 优先匹配含点号语义版本边界（如 `tool-2-0.1.0`），退化再匹配首个 `-<digit>`。
    let split_pos = (1..name_and_ver.len().saturating_sub(1))
        .find(|&i| {
            bytes[i] == b'-' && bytes[i + 1].is_ascii_digit() && name_and_ver[i + 1..].contains('.')
        })
        .or_else(|| {
            (1..name_and_ver.len().saturating_sub(1))
                .find(|&i| bytes[i] == b'-' && bytes[i + 1].is_ascii_digit())
        })?;
    let name = &name_and_ver[..split_pos];
    let ver = &name_and_ver[split_pos + 1..];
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

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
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

/// 修复原因/依据：索引与校验清单默认不得与安装包同走公共第三方镜像（防双源投毒），
/// 但须尊重用户显式配置的 `CustomOnly`（如离线内网镜像或测试 MockServer）。
pub(super) fn checksum_accel(accel: &DownloadAccelerationOptions) -> DownloadAccelerationOptions {
    let mut out = accel.clone();
    if out.mode == crate::domain::download_mirrors::MirrorMode::AutoFailover {
        out.mode = crate::domain::download_mirrors::MirrorMode::DirectFirst;
    }
    out
}

pub(crate) async fn fetch_catalog_index_with_fallback(
    cache_path: Option<&Path>,
    repo: &str,
    catalog_tag_override: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> (
    UpstreamCatalogSnapshot,
    Option<String>,
    bool,
    Option<String>,
) {
    let env_catalog_tag = std::env::var(PLUGIN_CATALOG_TAG_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let catalog_tag = catalog_tag_override
        .map(str::to_string)
        .or(env_catalog_tag)
        .unwrap_or_else(|| DEFAULT_CATALOG_RELEASE_TAG.to_string());

    let fallback = || match cache_path.and_then(load_cached_catalog) {
        Some(cached) => cached,
        None => curated_offline_catalog().clone(),
    };
    if !is_safe_github_repo(repo) || !is_safe_release_tag(&catalog_tag) {
        return (
            fallback(),
            None,
            false,
            Some(format!("非法的插件索引仓库或标签: {repo} / {catalog_tag}")),
        );
    }

    let client = match build_download_client() {
        Ok(c) => c,
        Err(e) => return (fallback(), None, false, Some(e)),
    };

    let direct_accel = checksum_accel(accel);
    let idx_url = github_release_asset_url(repo, &catalog_tag, PLUGINS_INDEX_FILENAME);
    let idx_cands =
        resolve_github_candidates_with_mode(&idx_url, PLUGINS_INDEX_FILENAME, None, &direct_accel);
    let sums_url = github_release_asset_url(repo, &catalog_tag, SHA256SUMS_FILENAME);
    let sums_cands =
        resolve_github_candidates_with_mode(&sums_url, SHA256SUMS_FILENAME, None, &direct_accel);

    let (idx_res, sums_res) = tokio::join!(
        fetch_text_with_failover(&client, &idx_cands, CATALOG_INDEX_MAX_BYTES),
        fetch_text_with_failover(&client, &sums_cands, SHA256SUMS_MAX_BYTES),
    );

    match idx_res {
        Ok((json_str, mirror)) => {
            let allow_unsigned = allow_unsigned_index();
            let expected_sha = sums_res.ok().and_then(|(sums_text, _)| {
                parse_sha256sums(&sums_text).remove(PLUGINS_INDEX_FILENAME)
            });
            match expected_sha {
                Some(expected) => {
                    let actual_sha = sha256_hex(json_str.as_bytes());
                    if actual_sha != expected {
                        tracing::warn!(
                            expected = %expected,
                            actual = %actual_sha,
                            "plugins-index.json SHA-256 校验不匹配，拒绝应用并回退本地缓存"
                        );
                        return (
                            fallback(),
                            None,
                            false,
                            Some("plugins-index.json SHA-256 校验失败".to_string()),
                        );
                    }
                }
                None if !allow_unsigned => {
                    tracing::warn!(
                        "plugins-index.json 缺少 SHA256SUMS.txt 对应校验和，fail-closed 回退本地缓存"
                    );
                    return (
                        fallback(),
                        None,
                        false,
                        Some("plugins-index.json 缺少 SHA-256 校验和".to_string()),
                    );
                }
                None => {}
            }
            match parse_plugins_index_json(&json_str) {
                Ok(snap) => {
                    if let Some(path) = cache_path {
                        save_catalog_cache(path, &json_str);
                    }
                    (snap, Some(mirror), true, None)
                }
                Err(err) => (fallback(), None, false, Some(err)),
            }
        }
        Err(err) => (fallback(), None, false, Some(err)),
    }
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
    if !is_safe_github_repo(repo) || !is_safe_release_tag(tag) {
        return (HashMap::new(), false);
    }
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
        if !is_safe_asset_name(&asset) {
            continue;
        }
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
    if !is_safe_github_repo(repo) || explicit_tag.is_some_and(|t| !is_safe_release_tag(t)) {
        return (
            tag_label.clone(),
            HashMap::new(),
            None,
            false,
            Some(format!("非法的插件校验仓库或标签: {repo} / {tag_label}")),
        );
    }
    let client = match build_download_client() {
        Ok(c) => c,
        Err(e) => return (tag_label, HashMap::new(), None, false, Some(e)),
    };
    let gh_url = match explicit_tag {
        None | Some("latest") => github_latest_asset_url(repo, SHA256SUMS_FILENAME),
        Some(tag) => github_release_asset_url(repo, tag, SHA256SUMS_FILENAME),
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
