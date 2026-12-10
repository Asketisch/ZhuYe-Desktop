//! 浏览器运行时多源加速探测、HTTP Range 断点续传与强制 SHA-256 校验封装。
//!
//! 通用下载与镜像校验原语已下沉至 [`crate::services::download`]，本模块保留
//! 浏览器运行时清单校验逻辑与兼容测试入口。

use std::path::Path;
use std::time::Duration;

use crate::domain::browser::runtime_manifest::{BrowserRuntimeManifest, MirrorCandidate};
pub use crate::services::download::{
    DownloadProgress, build_download_client, download_verified_file,
};

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);

/// 沿候选源顺序拉取并解析 `browser-runtime-manifest.json`。
pub async fn fetch_manifest_with_failover(
    client: &reqwest::Client,
    candidates: &[MirrorCandidate],
) -> Result<(BrowserRuntimeManifest, String), String> {
    if candidates.is_empty() {
        return Err("没有配置任何可用扩展清单候选地址".to_string());
    }
    let mut errors = Vec::new();
    for cand in candidates {
        match fetch_one_manifest(client, cand).await {
            Ok(m) => return Ok((m, cand.label.clone())),
            Err(err) => errors.push(format!("{} -> {err}", cand.label)),
        }
    }
    Err(format!(
        "所有浏览器运行时清单源均不可达：{}",
        errors.join("；")
    ))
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
