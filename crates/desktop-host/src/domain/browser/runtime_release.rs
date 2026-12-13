//! GitHub 浏览器运行时扩展 Release 最新版本发现、解析与版本号排序逻辑。

use std::cmp::Ordering;
use std::collections::HashSet;

use serde::Deserialize;

use super::runtime_manifest::{
    BROWSER_RUNTIME_TAG_PREFIX, DESKTOP_RELEASE_TAG_PREFIX, LATEST_BROWSER_RUNTIME_TAG,
    MirrorCandidate,
};
use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, MirrorMode, resolve_github_candidates_with_mode,
};

#[derive(Debug, Deserialize)]
struct GitHubReleaseSummary {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// 校验提取到的 tag 是否为合法的 `browser-runtime-v*` 或主版本同步 `v*` Release tag。
pub fn is_valid_runtime_version_tag(tag: &str) -> bool {
    let ver = tag
        .strip_prefix(BROWSER_RUNTIME_TAG_PREFIX)
        .or_else(|| tag.strip_prefix(DESKTOP_RELEASE_TAG_PREFIX));
    let Some(ver) = ver else {
        return false;
    };
    !ver.is_empty()
        && ver.chars().next().is_some_and(|c| c.is_ascii_digit())
        && ver
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// 校验证书/清单中声明的 `releaseTag` 是否安全可用。
pub fn is_safe_release_tag(tag: &str) -> bool {
    let t = tag.trim();
    !t.is_empty()
        && !t.contains("..")
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// 从 GitHub `releases.atom` XML 文本中提取所有 `browser-runtime-v*` Release tag。
pub fn parse_runtime_tags_from_atom(xml: &str) -> Vec<String> {
    let mut tags = parse_runtime_tags_from_links(xml);
    let mut rest = xml;
    while let Some(idx) = rest.find("<title>") {
        let after = &rest[idx + "<title>".len()..];
        if let Some(end) = after.find("</title>") {
            let candidate = after[..end].trim();
            if is_valid_runtime_version_tag(candidate) {
                tags.push(candidate.to_string());
            }
            rest = &after[end + "</title>".len()..];
        } else {
            break;
        }
    }
    sort_runtime_tags_desc(tags)
}

/// 从 GitHub Releases HTML 页面（如 `/releases?q=browser-runtime-v`）提取 `browser-runtime-v*` tag。
pub fn parse_runtime_tags_from_html(html: &str) -> Vec<String> {
    sort_runtime_tags_desc(parse_runtime_tags_from_links(html))
}

fn parse_runtime_tags_from_links(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let needle = "releases/tag/";
    let mut rest = text;
    while let Some(idx) = rest.find(needle) {
        let tag_start = &rest[idx + needle.len()..];
        let end = tag_start
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '_'))
            .unwrap_or(tag_start.len());
        let candidate = &tag_start[..end];
        if is_valid_runtime_version_tag(candidate) {
            tags.push(candidate.to_string());
        }
        rest = &tag_start[end..];
    }
    tags
}

/// 从 GitHub Releases API JSON 字节流中提取未草稿、非预发布的 `browser-runtime-v*` tag。
pub fn parse_runtime_tags_from_releases_json(bytes: &[u8]) -> Result<Vec<String>, String> {
    let releases: Vec<GitHubReleaseSummary> = serde_json::from_slice(bytes)
        .map_err(|e| format!("解析 GitHub Releases JSON 失败: {e}"))?;
    let tags = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease && is_valid_runtime_version_tag(r.tag_name.trim()))
        .map(|r| r.tag_name.trim().to_string())
        .collect();
    Ok(sort_runtime_tags_desc(tags))
}

/// 对发现的 `browser-runtime-v*` tag 去重并按语义版本号从高到低排序。
pub fn sort_runtime_tags_desc(tags: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut unique: Vec<String> = tags
        .into_iter()
        .filter(|t| is_valid_runtime_version_tag(t) && seen.insert(t.clone()))
        .collect();
    unique.sort_by(|a, b| compare_runtime_tags(b, a));
    unique
}

fn compare_runtime_tags(a: &str, b: &str) -> Ordering {
    let (nums_a, pre_a, hotfix_a) = parse_tag_version_key(a);
    let (nums_b, pre_b, hotfix_b) = parse_tag_version_key(b);
    nums_a
        .cmp(&nums_b)
        .then_with(|| pre_a.is_empty().cmp(&pre_b.is_empty()))
        .then_with(|| pre_a.cmp(pre_b))
        // 同语义版本下独立热修 tag 略优先于主版同步 tag，最终按字典序稳定比较
        .then_with(|| hotfix_a.cmp(&hotfix_b))
        .then_with(|| a.cmp(b))
}

fn parse_tag_version_key(tag: &str) -> (Vec<u64>, &str, bool) {
    let (raw, is_hotfix) = if let Some(rest) = tag.strip_prefix(BROWSER_RUNTIME_TAG_PREFIX) {
        (rest, true)
    } else if let Some(rest) = tag.strip_prefix(DESKTOP_RELEASE_TAG_PREFIX) {
        (rest, false)
    } else {
        (tag, false)
    };
    let (core, pre) = raw.split_once('-').unwrap_or((raw, ""));
    let nums = core
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    (nums, pre, is_hotfix)
}

/// 生成直连优先探针序列：`browser-runtime-latest`（兼容仅放行 `/releases/download/` 的国内代理）
/// 后接当前应用同版本 tag `v<CARGO_PKG_VERSION>`（当新版本升级 `IPC_PROTOCOL_VERSION` 时平滑回退同版产物）。
pub fn priority_runtime_tags(app_tag: &str) -> Vec<String> {
    let mut tags = vec![LATEST_BROWSER_RUNTIME_TAG.to_string()];
    let trimmed = app_tag.trim();
    if is_valid_runtime_version_tag(trimmed) && !tags.iter().any(|t| t == trimmed) {
        tags.push(trimmed.to_string());
    }
    tags
}

/// 将已发现的候选版本 tag 列表末尾补上 `browser-runtime-latest` 滚动别名兜底（若未包含）。
pub fn with_latest_alias_fallback(mut tags: Vec<String>) -> Vec<String> {
    if !tags.iter().any(|t| t == LATEST_BROWSER_RUNTIME_TAG) {
        tags.push(LATEST_BROWSER_RUNTIME_TAG.to_string());
    }
    tags
}

/// 生成 `releases.atom` 订阅源多路候选 URL（默认 `AutoFailover`：自定义代理 / `gh-proxy.com` / 直连）。
pub fn resolve_atom_discovery_urls(
    repo: &str,
    mirror_override: Option<&str>,
) -> Vec<MirrorCandidate> {
    resolve_atom_discovery_urls_with_mode(repo, mirror_override, MirrorMode::AutoFailover)
}

/// 按指定策略生成 `releases.atom` 订阅源多路候选 URL。
pub fn resolve_atom_discovery_urls_with_mode(
    repo: &str,
    mirror_override: Option<&str>,
    mode: MirrorMode,
) -> Vec<MirrorCandidate> {
    let clean_repo = repo.trim().trim_matches('/');
    let github_url = format!("https://github.com/{clean_repo}/releases.atom");
    resolve_github_candidates_with_mode(
        &github_url,
        "releases.atom",
        None,
        &DownloadAccelerationOptions {
            mode,
            custom_mirror: mirror_override.map(str::to_string),
        },
    )
}

/// 生成 `/releases` 发布列表页的多路候选 URL（默认 `AutoFailover`：自定义代理 / `gh-proxy.com` / 直连）。
pub fn resolve_releases_html_urls(
    repo: &str,
    mirror_override: Option<&str>,
) -> Vec<MirrorCandidate> {
    resolve_releases_html_urls_with_mode(repo, mirror_override, MirrorMode::AutoFailover)
}

/// 按指定策略生成 `/releases` 发布列表页的多路候选 URL。
pub fn resolve_releases_html_urls_with_mode(
    repo: &str,
    mirror_override: Option<&str>,
    mode: MirrorMode,
) -> Vec<MirrorCandidate> {
    let clean_repo = repo.trim().trim_matches('/');
    let github_url = format!("https://github.com/{clean_repo}/releases");
    resolve_github_candidates_with_mode(
        &github_url,
        "releases.html",
        None,
        &DownloadAccelerationOptions {
            mode,
            custom_mirror: mirror_override.map(str::to_string),
        },
    )
}

/// 返回 GitHub Releases API 列表地址（覆盖最近 100 条发布，防止主应用发版挤出 Atom 前 10 条）。
pub fn github_releases_api_url(repo: &str) -> String {
    let clean_repo = repo.trim().trim_matches('/');
    format!("https://api.github.com/repos/{clean_repo}/releases?per_page=100")
}
