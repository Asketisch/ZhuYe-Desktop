//! 浏览器运行时多源加速探测、HTTP Range 断点续传与强制 SHA-256 校验封装。
//!
//! 通用下载与镜像校验原语已下沉至 [`crate::services::download`]，本模块保留
//! 浏览器运行时清单校验逻辑与兼容测试入口。

use std::path::Path;
use std::time::Duration;

use crate::domain::browser::runtime_manifest::{BrowserRuntimeManifest, MirrorCandidate};
use crate::domain::browser::runtime_release::{
    github_releases_api_url, is_safe_release_tag, parse_runtime_tags_from_atom,
    parse_runtime_tags_from_html, parse_runtime_tags_from_releases_json, priority_runtime_tags,
    resolve_atom_discovery_urls_with_mode, resolve_releases_html_urls_with_mode,
    sort_runtime_tags_desc, with_latest_alias_fallback,
};
use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, resolve_github_api_candidates_with_mode,
};
pub use crate::services::download::{
    DownloadProgress, build_download_client, download_verified_file, fetch_text_with_failover,
};

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);
const DISCOVERY_MAX_BYTES: usize = 4 * 1024 * 1024;

/// 沿候选源顺序拉取并解析 `browser-runtime-manifest.json`。
pub async fn fetch_manifest_with_failover(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
) -> Result<(BrowserRuntimeManifest, String), String> {
    if candidates.is_empty() {
        return Err("获取浏览器运行时清单失败：没有配置任何可用候选地址".to_string());
    }
    let mut errors = Vec::new();
    for cand in candidates {
        match fetch_one_manifest(client, cand).await {
            Ok(m) => return Ok((m, cand.label.clone())),
            Err(err) => errors.push(format!("{} -> {err}", cand.label)),
        }
    }
    Err(format!(
        "获取浏览器运行时清单失败（全部源不可达）：{}",
        errors.join("；")
    ))
}

/// 从 GitHub `releases.atom` / Releases API / HTML 发现并按版本降序返回候选扩展 Release tag，
/// 并在末尾附加 `browser-runtime-latest` 滚动别名以兼容仅放行 `/releases/download/` 的国内代理。
pub async fn discover_runtime_tags(
    client: &reqwest::Client,
    repo: &str,
    mirror_override: Option<&str>,
) -> Vec<String> {
    let mut found = Vec::new();
    let mode = crate::services::download::global_accel_options().mode;
    let atom_cands = resolve_atom_discovery_urls_with_mode(repo, mirror_override, mode);
    if let Ok((xml, _)) = fetch_text_with_failover(client, &atom_cands, DISCOVERY_MAX_BYTES).await {
        found.extend(parse_runtime_tags_from_atom(&xml));
    }

    if found.is_empty() {
        let api_url = github_releases_api_url(repo);
        let api_cands = resolve_github_api_candidates_with_mode(
            &api_url,
            &DownloadAccelerationOptions {
                mode,
                custom_mirror: mirror_override.map(str::to_string),
            },
        );
        for cand in api_cands {
            if let Ok(resp) = tokio::time::timeout(
                MANIFEST_TIMEOUT,
                client
                    .get(&cand.url)
                    .header("Accept", "application/vnd.github+json")
                    .send(),
            )
            .await
                && let Ok(r) = resp
                && r.status().is_success()
                && let Ok(bytes) = tokio::time::timeout(MANIFEST_TIMEOUT, r.bytes()).await
                && let Ok(body) = bytes
                && body.len() <= DISCOVERY_MAX_BYTES
                && let Ok(api_tags) = parse_runtime_tags_from_releases_json(&body)
                && !api_tags.is_empty()
            {
                found.extend(api_tags);
                break;
            }
        }
    }

    if found.is_empty() {
        let html_cands = resolve_releases_html_urls_with_mode(repo, mirror_override, mode);
        if let Ok((html, _)) =
            fetch_text_with_failover(client, &html_cands, DISCOVERY_MAX_BYTES).await
        {
            found.extend(parse_runtime_tags_from_html(&html));
        }
    }

    with_latest_alias_fallback(sort_runtime_tags_desc(found))
}

/// 依次探测候选 Release tag，返回首个与当前 `IPC_PROTOCOL_VERSION` 兼容的清单及真实资产 tag。
pub async fn resolve_manifest_for_tags<F>(
    client: &reqwest::Client,
    repo: &str,
    tags: &[String],
    expected_ipc_version: u32,
    manifest_candidates_fn: F,
) -> Result<(BrowserRuntimeManifest, String, String), String>
where
    F: Fn(&str) -> Vec<MirrorCandidate>,
{
    if tags.is_empty() {
        return Err(format!(
            "获取浏览器运行时清单失败（{repo}）：未找到任何候选 Release tag"
        ));
    }
    let mut errors = Vec::new();
    for tag in tags {
        let cands = manifest_candidates_fn(tag);
        match fetch_manifest_with_failover(client, &cands).await {
            Ok((manifest, used_mirror)) => {
                if manifest.ipc_protocol_version != expected_ipc_version {
                    errors.push(format!(
                        "{tag} -> IPC 协议版本不兼容（要求 v{expected_ipc_version}，远端为 v{}）",
                        manifest.ipc_protocol_version
                    ));
                    continue;
                }
                let asset_tag = manifest
                    .release_tag
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| is_safe_release_tag(s))
                    .unwrap_or(tag.as_str())
                    .to_string();
                return Ok((manifest, asset_tag, used_mirror));
            }
            Err(err) => errors.push(format!("{tag} -> {err}")),
        }
    }
    Err(format!(
        "获取浏览器运行时清单失败（{repo}）：{}",
        errors.join("；")
    ))
}

/// 优先探测 `browser-runtime-latest` 与同版本 `v<CARGO_PKG_VERSION>`，未命中或协议不兼容时回退全量列表发现。
pub async fn resolve_latest_manifest_with_discovery<F>(
    client: &reqwest::Client,
    repo: &str,
    mirror_override: Option<&str>,
    explicit_tag: Option<&str>,
    app_tag: &str,
    expected_ipc_version: u32,
    manifest_candidates_fn: F,
) -> Result<(BrowserRuntimeManifest, String, String), String>
where
    F: Fn(&str) -> Vec<MirrorCandidate>,
{
    if let Some(tag) = explicit_tag.map(str::trim).filter(|s| !s.is_empty()) {
        return resolve_manifest_for_tags(
            client,
            repo,
            &[tag.to_string()],
            expected_ipc_version,
            manifest_candidates_fn,
        )
        .await;
    }

    let fast_tags = priority_runtime_tags(app_tag);
    let first_err = match resolve_manifest_for_tags(
        client,
        repo,
        &fast_tags,
        expected_ipc_version,
        &manifest_candidates_fn,
    )
    .await
    {
        Ok(found) => return Ok(found),
        Err(err) => err,
    };

    let discovered: Vec<String> = discover_runtime_tags(client, repo, mirror_override)
        .await
        .into_iter()
        .filter(|t| !fast_tags.contains(t))
        .collect();
    if discovered.is_empty() {
        return Err(first_err);
    }

    match resolve_manifest_for_tags(
        client,
        repo,
        &discovered,
        expected_ipc_version,
        &manifest_candidates_fn,
    )
    .await
    {
        Ok(found) => Ok(found),
        Err(second_err) => Err(format!("{first_err}；{second_err}")),
    }
}

async fn fetch_one_manifest(
    client: &reqwest::Client,
    cand: &MirrorCandidate,
) -> Result<BrowserRuntimeManifest, String> {
    let resp = tokio::time::timeout(MANIFEST_TIMEOUT, client.get(&cand.url).send())
        .await
        .map_err(|_| "请求超时".to_string())?
        .map_err(|e| format!("连接失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = tokio::time::timeout(MANIFEST_TIMEOUT, resp.bytes())
        .await
        .map_err(|_| "读取清单响应超时".to_string())?
        .map_err(|e| format!("读取响应失败: {e}"))?;
    let manifest: BrowserRuntimeManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("非有效 JSON 清单: {e}"))?;
    if manifest.schema_version != 1 {
        return Err(format!(
            "不支持的清单 schemaVersion: {}",
            manifest.schema_version
        ));
    }
    Ok(manifest)
}

/// 多路故障转移下载 CEF 归档（复用统一 Range 断点续传与 SHA-256 核验引擎）。
pub async fn download_verified_archive(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
    dest_archive: &Path,
    expected_sha256: Option<&str>,
    expected_size_bytes: Option<u64>,
    progress_tx: Option<&tokio::sync::mpsc::UnboundedSender<DownloadProgress>>,
) -> Result<(String, String), String> {
    download_verified_file(
        client,
        candidates,
        dest_archive,
        expected_sha256,
        expected_size_bytes,
        85,
        progress_tx,
    )
    .await
}

#[cfg(test)]
mod tests {
    use crate::services::download::part_file_path;
    use sha2::{Digest, Sha256};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn hex_sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[tokio::test]
    async fn failover_skips_404_and_corrupt_proxy_then_succeeds() {
        let server = MockServer::start().await;
        let good_payload = b"valid-tar-xz-payload-bytes-0123456789".to_vec();
        let expected = hex_sha256(&good_payload);

        Mock::given(method("GET"))
            .and(path("/mirror1/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/mirror2/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"tampered-bytes".to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/mirror3/pkg.tar.xz"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(good_payload.clone()))
            .mount(&server)
            .await;

        let cands = vec![
            MirrorCandidate {
                label: "源1".into(),
                url: format!("{}/mirror1/pkg.tar.xz", server.uri()),
            },
            MirrorCandidate {
                label: "被篡改源".into(),
                url: format!("{}/mirror2/pkg.tar.xz", server.uri()),
            },
            MirrorCandidate {
                label: "直连源".into(),
                url: format!("{}/mirror3/pkg.tar.xz", server.uri()),
            },
        ];

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("pkg.tar.xz");
        let client = build_download_client().unwrap();
        let (used, digest) = download_verified_archive(
            &client,
            &cands,
            &dest,
            Some(&expected),
            Some(good_payload.len() as u64),
            None,
        )
        .await
        .expect("failover should succeed");
        assert_eq!(used, "直连源");
        assert_eq!(digest, expected);
        assert_eq!(std::fs::read(&dest).unwrap(), good_payload);
        assert!(!part_file_path(&dest).exists());
    }

    #[tokio::test]
    async fn resumes_partial_download_with_206_and_verifies_full_sha256() {
        let server = MockServer::start().await;
        let full = b"0123456789abcdef-rest-of-archive".to_vec();
        let split = 10usize;
        let expected = hex_sha256(&full);

        Mock::given(method("GET"))
            .and(path("/archive.tar.xz"))
            .and(header("range", "bytes=10-"))
            .respond_with(
                ResponseTemplate::new(206)
                    .insert_header(
                        "Content-Range",
                        format!("bytes 10-{}/{}", full.len() - 1, full.len()),
                    )
                    .set_body_bytes(full[split..].to_vec()),
            )
            .mount(&server)
            .await;

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("archive.tar.xz");
        std::fs::write(part_file_path(&dest), &full[..split]).unwrap();

        let cands = vec![MirrorCandidate {
            label: "续传源".into(),
            url: format!("{}/archive.tar.xz", server.uri()),
        }];
        let client = build_download_client().unwrap();
        let (_, digest) = download_verified_archive(
            &client,
            &cands,
            &dest,
            Some(&expected),
            Some(full.len() as u64),
            None,
        )
        .await
        .expect("range resume should verify");
        assert_eq!(digest, expected);
        assert_eq!(std::fs::read(&dest).unwrap(), full);
    }

    #[tokio::test]
    async fn manifest_failover_rejects_html_200_page() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/proxy/manifest.json"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("<html>502 proxy error</html>"),
            )
            .mount(&server)
            .await;
        let valid_json = serde_json::json!({
            "schemaVersion": 1,
            "releaseVersion": "0.1.0",
            "cefVersion": "158.0.7",
            "ipcProtocolVersion": 1,
            "platforms": {}
        });
        Mock::given(method("GET"))
            .and(path("/direct/manifest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(valid_json))
            .mount(&server)
            .await;

        let cands = vec![
            MirrorCandidate {
                label: "代理HTML".into(),
                url: format!("{}/proxy/manifest.json", server.uri()),
            },
            MirrorCandidate {
                label: "直连".into(),
                url: format!("{}/direct/manifest.json", server.uri()),
            },
        ];
        let client = build_download_client().unwrap();
        let (manifest, label) = fetch_manifest_with_failover(&client, &cands).await.unwrap();
        assert_eq!(label, "直连");
        assert_eq!(manifest.release_version, "0.1.0");
    }
}
