//! 原生 Release Manifest 更新检查器（对齐 `src-tauri/src/commands/update.rs`）。

use std::sync::LazyLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 默认更新检查端点；可通过 `ZHUYE_UPDATE_URL` 环境变量覆盖。
const DEFAULT_UPDATE_URL: &str =
    "https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest";
const UPDATE_RESPONSE_MAX: usize = 16 * 1024 * 1024;

static UPDATER_HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::limited(4))
        .user_agent(concat!("ZhuYe-Desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
});

/// 更新检查结果（camelCase 字段语义对齐旧前端 DTO）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub release_notes: Option<String>,
    pub probed_at: i64,
    pub error: Option<String>,
}

/// 探测 GitHub Release 最新版本；离线或非 200 时优雅返回结构化错误而非阻断 UI。
pub async fn check_for_updates() -> UpdateInfo {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let current = env!("CARGO_PKG_VERSION").to_string();
    let url = std::env::var("ZHUYE_UPDATE_URL").unwrap_or_else(|_| DEFAULT_UPDATE_URL.to_string());

    match probe_release(&url).await {
        Ok((tag, html_url, notes)) => {
            let latest = tag.trim_start_matches('v').to_string();
            let upd = compare_versions(&latest, &current);
            UpdateInfo {
                current_version: current,
                latest_version: Some(latest),
                update_available: upd,
                release_url: html_url,
                release_notes: notes,
                probed_at: now,
                error: None,
            }
        }
        Err(err) => UpdateInfo {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: None,
            release_notes: None,
            probed_at: now,
            error: Some(err.to_string()),
        },
    }
}

async fn probe_release(url: &str) -> anyhow::Result<(String, Option<String>, Option<String>)> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        html_url: Option<String>,
        body: Option<String>,
    }

    let parsed =
        url::Url::parse(url.trim()).map_err(|e| anyhow::anyhow!("invalid update url: {e}"))?;
    let is_loopback = parsed
        .host_str()
        .is_some_and(|h| matches!(h, "127.0.0.1" | "localhost" | "[::1]" | "::1"));
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_loopback) {
        anyhow::bail!(
            "update endpoint must use https (found {}://)",
            parsed.scheme()
        );
    }

    let mut resp = UPDATER_HTTP
        .get(parsed)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("release probe failed: HTTP {}", resp.status());
    }
    if let Some(len) = resp.content_length()
        && len as usize > UPDATE_RESPONSE_MAX
    {
        anyhow::bail!("release manifest exceeds {UPDATE_RESPONSE_MAX} byte limit");
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len().saturating_add(chunk.len()) > UPDATE_RESPONSE_MAX {
            anyhow::bail!("release manifest exceeds {UPDATE_RESPONSE_MAX} byte limit");
        }
        body.extend_from_slice(&chunk);
    }
    let release: Release = serde_json::from_slice(&body)?;
    Ok((release.tag_name, release.html_url, release.body))
}

/// 比较简单语义化版本号（`latest > current` 返回 `true`）。
pub fn compare_versions(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> (u64, u64, u64) {
        let base = s.split('-').next().unwrap_or(s);
        let mut parts = base.split('.');
        let major = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let minor = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let patch = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        (major, minor, patch)
    };
    parse(latest) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::compare_versions;

    #[test]
    fn version_comparison_handles_semver_ordering() {
        assert!(compare_versions("0.0.9", "0.0.8"));
        assert!(compare_versions("0.1.0", "0.0.99"));
        assert!(!compare_versions("0.0.8", "0.0.8"));
        assert!(!compare_versions("0.0.7", "0.0.8"));
    }
}
