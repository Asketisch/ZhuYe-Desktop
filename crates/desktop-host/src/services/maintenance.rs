//! 安全扫描、发布更新检查与传统审批前缀白名单存储服务（UI 无关）。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use zhuye_integration::security_scan::SecurityScanReport;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, resolve_github_api_candidates_with_mode,
    resolve_github_candidates_with_mode,
};
use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const DEFAULT_UPDATE_URL: &str =
    "https://api.github.com/repos/Asketisch/ZhuYe-Desktop/releases/latest";
const DEFAULT_LATEST_JSON_URL: &str =
    "https://github.com/Asketisch/ZhuYe-Desktop/releases/latest/download/latest.json";
const DEFAULT_RELEASE_PAGE_BASE: &str = "https://github.com/Asketisch/ZhuYe-Desktop/releases/tag";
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

/// 探测远程发布清单以检查新版本（优先经 `gh-proxy.com` 加速并自动回退 GitHub 直连与无配额限制的 `latest.json`）。
pub async fn check_update(current_version: &str) -> UpdateInfo {
    if let Ok(explicit) = std::env::var("ZHUYE_UPDATE_URL")
        && !explicit.trim().is_empty()
    {
        return build_update_info_from_probe(current_version, probe_release(explicit.trim()).await);
    }
    let accel = crate::services::download::global_accel_options();
    check_update_with_endpoints(
        current_version,
        DEFAULT_UPDATE_URL,
        DEFAULT_LATEST_JSON_URL,
        &accel,
    )
    .await
}

async fn check_update_with_endpoints(
    current_version: &str,
    api_url: &str,
    latest_json_url: &str,
    accel: &DownloadAccelerationOptions,
) -> UpdateInfo {
    let api_cands = resolve_github_api_candidates_with_mode(api_url, accel);
    let mut last_err: Option<anyhow::Error> = None;
    for cand in api_cands {
        match probe_release(&cand.url).await {
            Ok(rel) => return build_update_info_from_probe(current_version, Ok(rel)),
            Err(e) => last_err = Some(e),
        }
    }

    // 共享代理访问 GitHub REST API 触发匿名限流(403/429)或不可达时，回退拉取无 API 配额限制的 latest.json。
    let json_cands =
        resolve_github_candidates_with_mode(latest_json_url, "latest.json", None, accel);
    for cand in json_cands {
        match probe_latest_json(&cand.url).await {
            Ok(rel) => return build_update_info_from_probe(current_version, Ok(rel)),
            Err(e) => last_err = Some(e),
        }
    }

    let err =
        last_err.unwrap_or_else(|| anyhow::anyhow!("no update endpoint candidates available"));
    build_update_info_from_probe(current_version, Err(err))
}

fn build_update_info_from_probe(
    current_version: &str,
    res: anyhow::Result<(String, Option<String>, Option<String>)>,
) -> UpdateInfo {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match res {
        Ok((tag, html_url, notes)) => {
            let latest = tag.trim_start_matches(['v', 'V']).to_string();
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

async fn fetch_validated_bytes(url: &str, accept: &str) -> anyhow::Result<Vec<u8>> {
    let parsed = url::Url::parse(url)?;
    let is_loopback = parsed.host_str().is_some_and(|h| {
        h == "127.0.0.1" || h == "::1" || h == "[::1]" || h.eq_ignore_ascii_case("localhost")
    });
    if parsed.scheme() != "https" && !(parsed.scheme() == "http" && is_loopback) {
        anyhow::bail!("update URL must use HTTPS (or loopback HTTP for testing)");
    }
    // 修复原因/依据：阻止 HTTPS 更新检查请求通过 3xx 重定向降级到明文 HTTP。
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        if attempt.previous().iter().any(|u| u.scheme() == "https")
            && attempt.url().scheme() == "http"
        {
            return attempt.error("refusing HTTPS to HTTP redirect downgrade");
        }
        attempt.follow()
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .redirect(redirect_policy)
        .user_agent(concat!("ZhuYe-Desktop/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let mut resp = client.get(parsed).header("Accept", accept).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow::anyhow!("HTTP {}", resp.status()));
    }
    // 修复原因/依据：此前调用 resp.bytes() 会先将任意体积响应全量读入内存再检查上限，改为先查 Content-Length 再流式分块限长。
    if let Some(len) = resp.content_length()
        && len > UPDATE_RESPONSE_MAX as u64
    {
        return Err(anyhow::anyhow!(
            "release manifest exceeds {UPDATE_RESPONSE_MAX} byte limit"
        ));
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if out.len().saturating_add(chunk.len()) > UPDATE_RESPONSE_MAX {
            return Err(anyhow::anyhow!(
                "release manifest exceeds {UPDATE_RESPONSE_MAX} byte limit"
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

async fn probe_release(url: &str) -> anyhow::Result<(String, Option<String>, Option<String>)> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        html_url: Option<String>,
        body: Option<String>,
    }
    let bytes = fetch_validated_bytes(url, "application/vnd.github+json").await?;
    let rel: Release = serde_json::from_slice(&bytes)?;
    Ok((rel.tag_name, rel.html_url, rel.body))
}

async fn probe_latest_json(url: &str) -> anyhow::Result<(String, Option<String>, Option<String>)> {
    #[derive(Deserialize)]
    struct LatestManifest {
        version: String,
        notes: Option<String>,
    }
    let bytes = fetch_validated_bytes(url, "application/json").await?;
    let man: LatestManifest = serde_json::from_slice(&bytes)?;
    let ver = man.version.trim().trim_start_matches(['v', 'V']);
    if ver.is_empty() {
        anyhow::bail!("latest.json version field is empty");
    }
    Ok((
        format!("v{ver}"),
        Some(format!("{DEFAULT_RELEASE_PAGE_BASE}/v{ver}")),
        man.notes,
    ))
}

#[derive(Debug, Eq, PartialEq)]
enum PreIdent<'a> {
    Num(u64),
    Str(&'a str),
}

impl Ord for PreIdent<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Num(_), Self::Str(_)) => Ordering::Less,
            (Self::Str(_), Self::Num(_)) => Ordering::Greater,
            (Self::Str(a), Self::Str(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(s: &str) -> ((u64, u64, u64), Option<Vec<PreIdent<'_>>>) {
    let stripped = s.trim().trim_start_matches(['v', 'V']);
    let no_build = stripped.split('+').next().unwrap_or(stripped);
    let (core, pre) = match no_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (no_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let pre_idents = pre.filter(|p| !p.is_empty()).map(|p| {
        p.split('.')
            .map(|id| match id.parse::<u64>() {
                Ok(n) => PreIdent::Num(n),
                Err(_) => PreIdent::Str(id),
            })
            .collect()
    });
    ((major, minor, patch), pre_idents)
}

/// 语义化版本号比较（遵循 SemVer 2.0.0 预发布排序并忽略 `+build` 元数据）。
pub fn compare_versions(latest: &str, current: &str) -> bool {
    let (l_core, l_pre) = parse_semver(latest);
    let (c_core, c_pre) = parse_semver(current);
    match l_core.cmp(&c_core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (l_pre, c_pre) {
            (None, Some(_)) => true,  // 正式版 > 同版本预发布
            (Some(_), None) => false, // 预发布 < 同版本正式版
            (None, None) => false,
            (Some(lp), Some(cp)) => lp > cp,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{compare_versions, probe_release};

    #[test]
    fn compare_versions_orders_semver_tuples() {
        assert!(compare_versions("0.2.0", "0.1.9"));
        assert!(compare_versions("v1.0.0", "1.0.0-rc.1"));
        assert!(!compare_versions("1.0.0-rc.1", "1.0.0"));
        assert!(compare_versions("1.0.0-alpha.2", "1.0.0-alpha.1"));
        assert!(compare_versions("1.0.0-10", "1.0.0-2"));
        assert!(compare_versions("1.0.0-alpha.beta", "1.0.0-alpha.1"));
        assert!(!compare_versions("1.0.0+build.2", "1.0.0+build.1"));
        assert!(!compare_versions("0.0.8", "0.0.8"));
        assert!(!compare_versions("0.0.7", "0.0.8"));
    }

    #[tokio::test]
    async fn probe_release_rejects_non_https_non_loopback_urls() {
        let err = probe_release("http://example.com/releases/latest")
            .await
            .expect_err("明文非回环 HTTP 更新源必须被拒绝");
        assert!(err.to_string().contains("HTTPS"));
    }

    #[tokio::test]
    async fn check_update_falls_back_from_rate_limited_api_to_latest_json() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/releases/latest"))
            .respond_with(ResponseTemplate::new(403).set_body_string("rate limit exceeded"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/latest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "version": "9.9.9",
                "notes": "Accelerated release notes"
            })))
            .mount(&server)
            .await;

        let info = super::check_update_with_endpoints(
            "0.1.0",
            &format!("{}/api/releases/latest", server.uri()),
            &format!("{}/latest.json", server.uri()),
            &super::DownloadAccelerationOptions {
                mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                custom_mirror: Some(format!("{}/", server.uri())),
            },
        )
        .await;
        assert!(info.error.is_none(), "unexpected error: {:?}", info.error);
        assert!(info.update_available);
        assert_eq!(info.latest_version.as_deref(), Some("9.9.9"));
        assert_eq!(
            info.release_url.as_deref(),
            Some("https://github.com/Asketisch/ZhuYe-Desktop/releases/tag/v9.9.9")
        );
    }

    #[tokio::test]
    async fn fetch_validated_bytes_rejects_oversized_content_length_and_stream() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 使用原始 TCP 回传真实超限 Content-Length（不发正文），验证客户端读头后立即中止而非等待或缓冲。
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hdr_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = sock.read(&mut req_buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    super::UPDATE_RESPONSE_MAX + 1
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let err = super::fetch_validated_bytes(
            &format!("http://{addr}/too-big-header"),
            "application/json",
        )
        .await
        .expect_err("超限 Content-Length 应在读取正文前直接拒绝");
        let _ = hdr_task.await;
        assert!(err.to_string().contains("byte limit"), "实际错误: {err}");

        // 使用分块传输（无 Content-Length 头）真正覆盖流式累加超限中止分支。
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let chunk_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener2.accept().await {
                let mut req_buf = [0u8; 512];
                let _ = sock.read(&mut req_buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")
                    .await;
                let block = vec![b'a'; 64 * 1024];
                let chunk_hdr = format!("{:x}\r\n", block.len());
                let total_chunks = (super::UPDATE_RESPONSE_MAX / block.len()) + 2;
                for _ in 0..total_chunks {
                    if sock.write_all(chunk_hdr.as_bytes()).await.is_err()
                        || sock.write_all(&block).await.is_err()
                        || sock.write_all(b"\r\n").await.is_err()
                    {
                        break;
                    }
                }
                let _ = sock.write_all(b"0\r\n\r\n").await;
            }
        });
        let err_body = super::fetch_validated_bytes(
            &format!("http://{addr2}/too-big-body"),
            "application/json",
        )
        .await
        .expect_err("超限响应流应在累加阶段中止");
        let _ = chunk_task.await;
        assert!(
            err_body.to_string().contains("byte limit"),
            "实际错误: {err_body}"
        );
    }
}
