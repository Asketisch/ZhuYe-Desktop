//! 安全扫描、发布更新检查与传统审批前缀白名单存储服务（UI 无关）。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_integration::security_scan::SecurityScanReport;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const DEFAULT_UPDATE_URL: &str =
    "https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest";
const UPDATE_RESPONSE_MAX: usize = 16 * 1024 * 1024;

/// 应用版本更新探测结果（camelCase 出线）。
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

/// Cargo Audit 工作区安全扫描结果。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityScanResult {
    pub ran: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub summary: String,
}

impl From<SecurityScanReport> for SecurityScanResult {
    fn from(r: SecurityScanReport) -> Self {
        Self {
            ran: r.ran,
            exit_code: r.exit_code,
            output: r.output,
            summary: r.summary,
        }
    }
}

/// 在当前工作区执行一次有界超时（30s）的 `cargo audit`。
pub async fn run_security_scan(agent: &MinimalAgent) -> HostResult<SecurityScanResult> {
    let workspace: PathBuf = agent.workspace();
    let report = tokio::task::spawn_blocking(move || {
        zhuye_integration::security_scan::run_cargo_audit(Some(&workspace))
    })
    .await
    .map_err(|e| HostError {
        msg: format!("security scan task failed: {e}"),
    })?;
    Ok(report.into())
}

/// 探测远程发布清单以检查新版本（失败时返回带 `error` 的非阻断结果）。
pub async fn check_update(current_version: &str) -> UpdateInfo {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let url = std::env::var("ZHUYE_UPDATE_URL").unwrap_or_else(|_| DEFAULT_UPDATE_URL.to_string());
    match probe_release(&url).await {
        Ok((tag, html_url, notes)) => {
            let latest = tag.trim_start_matches('v').to_string();
            let update_available = compare_versions(&latest, current_version);
            UpdateInfo {
                current_version: current_version.to_string(),
                latest_version: Some(latest),
                update_available,
                release_url: html_url,
                release_notes: notes,
                probed_at: now,
                error: None,
            }
        }
        Err(e) => UpdateInfo {
            current_version: current_version.to_string(),
            latest_version: None,
            update_available: false,
            release_url: None,
            release_notes: None,
            probed_at: now,
            error: Some(e.to_string()),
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
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("ZhuYe-Desktop")
        .build()?;
    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow::anyhow!("HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > UPDATE_RESPONSE_MAX {
        return Err(anyhow::anyhow!(
            "release manifest exceeds {UPDATE_RESPONSE_MAX} byte limit"
        ));
    }
    let rel: Release = serde_json::from_slice(&bytes)?;
    Ok((rel.tag_name, rel.html_url, rel.body))
}

/// 语义化点分版本号比较。
pub fn compare_versions(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u32> { s.split('.').filter_map(|p| p.parse().ok()).collect() };
    parse(latest) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::compare_versions;

    #[test]
    fn compare_versions_orders_semver_tuples() {
        assert!(compare_versions("0.2.0", "0.1.9"));
        assert!(!compare_versions("0.0.8", "0.0.8"));
        assert!(!compare_versions("0.0.7", "0.0.8"));
    }
}
