//! 通用 GitHub / HuggingFace 下载加速镜像链与平台架构解析。
//!
//! 统一服务浏览器 CEF 运行时扩展、官方 GitHub Release 插件包、
//! `memory-distill` 本地 GGUF 模型与 Skills / Marketplace 拉取，避免各模块重复实现代理表。

use serde::{Deserialize, Serialize};

/// 内置 GitHub Releases / Raw 加速代理列表（面向全球及中国大陆：`gh-proxy.com` 首选，含 `gh-proxy.org` 与 `ghfast.top` 备用）。
pub const BUILTIN_GITHUB_PROXIES: &[(&str, &str)] = &[
    ("gh-proxy.com", "https://gh-proxy.com/"),
    ("gh-proxy.org", "https://gh-proxy.org/"),
    ("ghfast.top", "https://ghfast.top/"),
];

/// 可选环境变量：覆盖默认 GitHub 加速代理前缀（例如 `https://gh-proxy.com/`）。
pub const GITHUB_PROXY_ENV: &str = "ZHUYE_GITHUB_PROXY";

/// 内置 HuggingFace 模型加速镜像站。
pub const BUILTIN_HF_MIRRORS: &[(&str, &str)] = &[("hf-mirror.com", "https://hf-mirror.com")];

/// 下载加速路由策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MirrorMode {
    /// 自动加速（默认）：自定义镜像 → 内置加速镜像 → 源站直连。
    #[default]
    AutoFailover,
    /// 源站直连优先，失败后再尝试自定义与内置镜像。
    DirectFirst,
    /// 仅使用用户自定义镜像地址。
    CustomOnly,
}

/// 下载加速配置参数。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadAccelerationOptions {
    /// 镜像路由策略。
    #[serde(default)]
    pub mode: MirrorMode,
    /// 可选自定义镜像基址或代理前缀（例如 `https://gh-proxy.com/`）。
    #[serde(default)]
    pub custom_mirror: Option<String>,
}

/// 单个带名称标识的下载候选地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorCandidate {
    /// 源显示名（如 `"gh-proxy.com"` / `"GitHub 直连"` / `"hf-mirror.com"`）。
    pub label: String,
    /// 完整 HTTPS 请求地址。
    pub url: String,
}

/// 构造 GitHub Releases 指定 tag 的资产直链。
pub fn github_release_asset_url(repo: &str, tag: &str, file_name: &str) -> String {
    let repo = repo.trim().trim_matches('/');
    let tag = tag.trim().trim_matches('/');
    let file = file_name.trim().trim_start_matches('/');
    format!("https://github.com/{repo}/releases/download/{tag}/{file}")
}

/// 构造 GitHub Releases 最新版本的资产直链（`releases/latest/download`）。
pub fn github_latest_asset_url(repo: &str, file_name: &str) -> String {
    let repo = repo.trim().trim_matches('/');
    let file = file_name.trim().trim_start_matches('/');
    format!("https://github.com/{repo}/releases/latest/download/{file}")
}

/// 构造 HuggingFace 模型文件直链（`resolve/<revision>/<file_name>`）。
pub fn hf_model_resolve_url(repo: &str, revision: &str, file_name: &str) -> String {
    let repo = repo.trim().trim_matches('/');
    let rev = revision.trim().trim_matches('/');
    let file = file_name.trim().trim_start_matches('/');
    format!("https://huggingface.co/{repo}/resolve/{rev}/{file}")
}

/// 判定 GitHub URL 是否需要全协议能力代理（REST API / Releases Atom / HTML 页面，需跳过仅放行下载的镜像以免 403）。
pub fn github_url_requires_full_proxy(github_url: &str) -> bool {
    let clean = github_url.split('?').next().unwrap_or(github_url);
    clean.starts_with("https://api.github.com/")
        || clean.ends_with("/releases.atom")
        || clean.ends_with("/releases")
}

/// 生成 GitHub API（`api.github.com`）多路候选地址：优先 `gh-proxy.com`（及自定义代理），失败回退 GitHub 直连。
pub fn resolve_github_api_candidates_with_mode(
    api_url: &str,
    opts: &DownloadAccelerationOptions,
) -> Vec<MirrorCandidate> {
    let mut out = Vec::new();
    let custom_raw = opts
        .custom_mirror
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let push_custom = |list: &mut Vec<MirrorCandidate>| {
        let Some(raw) = custom_raw else {
            return;
        };
        let trimmed = raw.trim_end_matches('/');
        if looks_like_github_proxy(trimmed) || !trimmed.ends_with(".json") {
            push_unique(
                list,
                "自定义加速代理".to_string(),
                format!("{trimmed}/{api_url}"),
            );
        }
    };
    let push_builtin = |list: &mut Vec<MirrorCandidate>| {
        for (label, prefix) in BUILTIN_GITHUB_PROXIES {
            if github_url_requires_full_proxy(api_url)
                && !matches!(*label, "gh-proxy.com" | "gh-proxy.org")
            {
                continue;
            }
            let base = prefix.trim_end_matches('/');
            push_unique(list, (*label).to_string(), format!("{base}/{api_url}"));
        }
    };
    let push_direct = |list: &mut Vec<MirrorCandidate>| {
        push_unique(list, "GitHub 直连".to_string(), api_url.to_string());
    };

    match opts.mode {
        MirrorMode::AutoFailover => {
            push_custom(&mut out);
            push_builtin(&mut out);
            push_direct(&mut out);
        }
        MirrorMode::DirectFirst => {
            push_direct(&mut out);
            push_custom(&mut out);
            push_builtin(&mut out);
        }
        MirrorMode::CustomOnly => {
            push_custom(&mut out);
            if out.is_empty() {
                push_direct(&mut out);
            }
        }
    }
    out
}

/// 生成按策略排序的 GitHub 资源候选下载地址列表。
pub fn resolve_github_candidates_with_mode(
    github_url: &str,
    file_name: &str,
    direct_json_file: Option<&str>,
    opts: &DownloadAccelerationOptions,
) -> Vec<MirrorCandidate> {
    let mut out = Vec::new();
    let custom_raw = opts
        .custom_mirror
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let push_custom = |list: &mut Vec<MirrorCandidate>| {
        let Some(raw) = custom_raw else {
            return;
        };
        let trimmed = raw.trim_end_matches('/');
        if trimmed.ends_with(".json") {
            let url = if direct_json_file == Some(file_name) {
                trimmed.to_string()
            } else {
                let parent = trimmed.rsplit_once('/').map_or(trimmed, |(p, _)| p);
                format!("{parent}/{file_name}")
            };
            push_unique(list, "自定义源".to_string(), url);
        } else if looks_like_github_proxy(trimmed) {
            push_unique(
                list,
                "自定义加速代理".to_string(),
                format!("{trimmed}/{github_url}"),
            );
        } else {
            push_unique(
                list,
                "自定义镜像".to_string(),
                format!("{trimmed}/{file_name}"),
            );
            push_unique(
                list,
                "自定义代理".to_string(),
                format!("{trimmed}/{github_url}"),
            );
        }
    };

    let push_builtin = |list: &mut Vec<MirrorCandidate>| {
        let full_proxy_only = github_url_requires_full_proxy(github_url);
        for (label, prefix) in BUILTIN_GITHUB_PROXIES {
            if full_proxy_only && !matches!(*label, "gh-proxy.com" | "gh-proxy.org") {
                continue;
            }
            let base = prefix.trim_end_matches('/');
            push_unique(list, (*label).to_string(), format!("{base}/{github_url}"));
        }
    };

    let push_direct = |list: &mut Vec<MirrorCandidate>| {
        push_unique(list, "GitHub 直连".to_string(), github_url.to_string());
    };

    match opts.mode {
        MirrorMode::AutoFailover => {
            push_custom(&mut out);
            push_builtin(&mut out);
            push_direct(&mut out);
        }
        MirrorMode::DirectFirst => {
            push_direct(&mut out);
            push_custom(&mut out);
            push_builtin(&mut out);
        }
        MirrorMode::CustomOnly => {
            push_custom(&mut out);
            if out.is_empty() {
                push_direct(&mut out);
            }
        }
    }
    out
}

/// 生成按策略排序的 HuggingFace 模型下载候选地址列表（`hf-mirror.com` ↔ 官方直连）。
pub fn resolve_hf_candidates(
    repo: &str,
    revision: &str,
    file_name: &str,
    opts: &DownloadAccelerationOptions,
) -> Vec<MirrorCandidate> {
    let repo = repo.trim().trim_matches('/');
    let rev = revision.trim().trim_matches('/');
    let file = file_name.trim().trim_start_matches('/');
    let direct_url = hf_model_resolve_url(repo, rev, file);

    let env_endpoint = std::env::var("HF_ENDPOINT").ok();
    let custom_raw = opts
        .custom_mirror
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            env_endpoint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    let mut out = Vec::new();
    let push_custom = |list: &mut Vec<MirrorCandidate>| {
        if let Some(raw) = custom_raw {
            let base = raw.trim_end_matches('/');
            push_unique(
                list,
                "自定义 HF 镜像".to_string(),
                format!("{base}/{repo}/resolve/{rev}/{file}"),
            );
        }
    };
    let push_builtin = |list: &mut Vec<MirrorCandidate>| {
        for (label, base) in BUILTIN_HF_MIRRORS {
            let base = base.trim_end_matches('/');
            push_unique(
                list,
                (*label).to_string(),
                format!("{base}/{repo}/resolve/{rev}/{file}"),
            );
        }
    };
    let push_direct = |list: &mut Vec<MirrorCandidate>| {
        push_unique(list, "HuggingFace 直连".to_string(), direct_url.clone());
    };

    match opts.mode {
        MirrorMode::AutoFailover => {
            push_custom(&mut out);
            push_builtin(&mut out);
            push_direct(&mut out);
        }
        MirrorMode::DirectFirst => {
            push_direct(&mut out);
            push_custom(&mut out);
            push_builtin(&mut out);
        }
        MirrorMode::CustomOnly => {
            push_custom(&mut out);
            if out.is_empty() {
                push_direct(&mut out);
            }
        }
    }
    out
}

/// 返回当前宿主 OS + CPU 架构对应的上游插件发布目标 triple（如 `aarch64-apple-darwin`）。
pub fn current_plugin_target_triple() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        ("windows", "aarch64") => Some("aarch64-pc-windows-msvc"),
        _ => None,
    }
}

/// 返回当前宿主 OS + CPU 架构对应的短平台标识（与上游 `zhuye-plugin` 多架构 `bin/<slug>/` 口径一致）。
pub fn current_plugin_platform_slug() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("darwin-arm64"),
        ("macos", "x86_64") => Some("darwin-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        ("windows", "x86_64") => Some("win32-x64"),
        ("windows", "aarch64") => Some("win32-arm64"),
        _ => None,
    }
}

/// 将上游 target triple 或平台 slug 映射为简洁可读的跨平台徽标文案。
pub fn plugin_target_short_label(target: &str) -> &str {
    match target {
        "aarch64-apple-darwin" | "darwin-arm64" => "macOS arm64",
        "x86_64-apple-darwin" | "darwin-x64" => "macOS x64",
        "x86_64-unknown-linux-gnu" | "linux-x64" => "Linux x64",
        "aarch64-unknown-linux-gnu" | "linux-arm64" => "Linux arm64",
        "x86_64-pc-windows-msvc" | "win32-x64" => "Win x64",
        "aarch64-pc-windows-msvc" | "win32-arm64" => "Win arm64",
        other => other,
    }
}

/// 判断插件 `bin/` 子目录名（triple 或 slug）是否命中当前宿主平台。
pub fn plugin_target_matches_host(
    entry: &str,
    host_triple: Option<&str>,
    host_slug: Option<&str>,
) -> bool {
    host_triple.is_some_and(|t| t == entry) || host_slug.is_some_and(|s| s == entry)
}

fn push_unique(out: &mut Vec<MirrorCandidate>, label: String, url: String) {
    if !url.is_empty() && !out.iter().any(|c| c.url == url) {
        out.push(MirrorCandidate { label, url });
    }
}

pub(crate) fn looks_like_github_proxy(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    lower.contains("gh-proxy")
        || lower.contains("ghproxy")
        || lower.contains("ghfast")
        || lower.ends_with("https:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_failover_puts_custom_then_proxies_then_direct() {
        let gh = github_latest_asset_url("Asketisch/ZhuYe", "SHA256SUMS.txt");
        let opts = DownloadAccelerationOptions {
            mode: MirrorMode::AutoFailover,
            custom_mirror: Some("https://my-ghproxy.example.com/".into()),
        };
        let cands = resolve_github_candidates_with_mode(&gh, "SHA256SUMS.txt", None, &opts);
        assert_eq!(cands[0].label, "自定义加速代理");
        assert!(cands.iter().any(|c| c.label == "gh-proxy.com"));
        assert_eq!(cands.last().unwrap().label, "GitHub 直连");
    }

    #[test]
    fn direct_first_puts_github_direct_first() {
        let gh = github_latest_asset_url("Asketisch/ZhuYe", "SHA256SUMS.txt");
        let opts = DownloadAccelerationOptions {
            mode: MirrorMode::DirectFirst,
            custom_mirror: None,
        };
        let cands = resolve_github_candidates_with_mode(&gh, "SHA256SUMS.txt", None, &opts);
        assert_eq!(cands[0].label, "GitHub 直连");
        assert_eq!(cands[1].label, "gh-proxy.com");
    }

    #[test]
    fn api_and_atom_candidates_prefer_gh_proxy_and_skip_asset_only_mirrors() {
        let atom = "https://github.com/Asketisch/ZhuYe/releases.atom";
        let atom_cands = resolve_github_candidates_with_mode(
            atom,
            "releases.atom",
            None,
            &DownloadAccelerationOptions::default(),
        );
        assert_eq!(atom_cands[0].label, "gh-proxy.com");
        assert!(!atom_cands.iter().any(|c| c.label == "ghfast.top"));
        assert_eq!(atom_cands.last().unwrap().label, "GitHub 直连");

        let api = "https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest";
        let api_cands =
            resolve_github_api_candidates_with_mode(api, &DownloadAccelerationOptions::default());
        assert_eq!(api_cands[0].label, "gh-proxy.com");
        assert_eq!(
            api_cands[0].url,
            "https://gh-proxy.com/https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest"
        );
        assert!(!api_cands.iter().any(|c| c.label == "ghfast.top"));
        assert_eq!(api_cands.last().unwrap().label, "GitHub 直连");
    }

    #[test]
    fn hf_candidates_include_hf_mirror_before_direct() {
        let opts = DownloadAccelerationOptions::default();
        let cands = resolve_hf_candidates(
            "LiquidAI/LFM2.5-350M-GGUF",
            "main",
            "LFM2.5-350M-QAD-Q4_0.gguf",
            &opts,
        );
        assert_eq!(cands[0].label, "hf-mirror.com");
        assert!(cands[0].url.starts_with("https://hf-mirror.com/"));
        assert_eq!(cands.last().unwrap().label, "HuggingFace 直连");
    }
}
