//! 官方 GitHub Release 插件加速下载、SHA-256 核验与安装激活服务。

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, MirrorCandidate, current_plugin_target_triple,
    github_latest_asset_url, github_release_asset_url, resolve_github_candidates_with_mode,
};
use crate::error::{HostError, HostResult};
use crate::services::download::{
    DownloadProgress, build_download_client, download_verified_file, fetch_text_with_failover,
};
use crate::state::MinimalAgent;

use super::marketplace_ops::install_plugin_archive;
use super::release_catalog::{
    SHA256SUMS_FILENAME, default_release_asset_name, effective_plugin_repo_and_tag,
    find_curated_spec, is_prebuilt_target_supported, parse_sha256sums,
};
use super::release_checksums::fetch_catalog_index_with_fallback;
use super::upstream_catalog::{
    SUPPORTED_PLUGIN_TARGETS, UpstreamReleasePlugin, default_catalog_cache_path,
    load_cached_catalog,
};

const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;

/// 下载并安装官方 Release 插件的请求参数。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallRequest {
    pub plugin_name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub release_tag: Option<String>,
    #[serde(default)]
    pub asset_name: Option<String>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default = "default_true")]
    pub auto_enable: bool,
    #[serde(default)]
    pub accel: DownloadAccelerationOptions,
}

fn default_true() -> bool {
    true
}

/// 官方插件下载安装完成回执。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallOutcome {
    pub plugin_id: String,
    pub asset_name: String,
    pub used_mirror: String,
    pub sha256: String,
    pub enabled: bool,
}

async fn resolve_spec_for_install(
    name: &str,
    repo: &str,
    req: &PluginInstallRequest,
) -> HostResult<UpstreamReleasePlugin> {
    let cache_path = default_catalog_cache_path();
    if let Some(cached) = load_cached_catalog(&cache_path)
        && let Some(found) = cached.binary_release.into_iter().find(|p| p.name == name)
    {
        return Ok(found);
    }
    if req.release_tag.is_some() && req.asset_name.is_some() {
        return Ok(UpstreamReleasePlugin {
            name: name.to_string(),
            fallback_version: req.version.clone().unwrap_or_else(|| "0.1.0".to_string()),
            release_tag: req.release_tag.clone().unwrap_or_default(),
            summary: String::new(),
            capabilities: String::new(),
            targets: SUPPORTED_PLUGIN_TARGETS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            has_zip: true,
            requires_model: name == "memory-distill",
        });
    }
    let (remote_cat, _, reachable, _) =
        fetch_catalog_index_with_fallback(Some(&cache_path), repo, None, &req.accel).await;
    if reachable
        && let Some(found) = remote_cat
            .binary_release
            .into_iter()
            .find(|p| p.name == name)
    {
        return Ok(found);
    }
    find_curated_spec(name).cloned().ok_or_else(|| HostError {
        msg: format!("未知官方发布插件: {name}"),
    })
}

/// 从 GitHub Releases（自动走镜像故障转移链）下载、校验并安装指定官方插件。
pub async fn download_and_install_release_plugin(
    agent: &MinimalAgent,
    req: PluginInstallRequest,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> HostResult<PluginInstallOutcome> {
    let plugin_name = req.plugin_name.trim();
    let (repo, env_tag) = effective_plugin_repo_and_tag();
    let spec = resolve_spec_for_install(plugin_name, &repo, &req).await?;
    let tag = req
        .release_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(env_tag)
        .unwrap_or_else(|| spec.release_tag.clone());

    let target_triple = current_plugin_target_triple().ok_or_else(|| HostError {
        msg: format!(
            "当前系统架构 ({}/{}) 暂不提供官方预编插件（支持：{}）",
            std::env::consts::OS,
            std::env::consts::ARCH,
            spec.targets.join(", ")
        ),
    })?;
    let target_allowed = is_prebuilt_target_supported(Some(target_triple))
        && spec.targets.iter().any(|allowed| allowed == target_triple);
    if !target_allowed {
        return Err(HostError {
            msg: format!(
                "当前平台 ({target_triple}) 暂不支持 {} 预编插件（支持：{}）",
                spec.name,
                spec.targets.join(", ")
            ),
        });
    }

    let asset_name = req.asset_name.clone().unwrap_or_else(|| {
        let ver = req
            .version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&spec.fallback_version);
        default_release_asset_name(&spec, ver, target_triple)
    });

    let client = build_download_client().map_err(|msg| HostError { msg })?;
    let expected_sha = match req
        .expected_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(hex) => hex.to_ascii_lowercase(),
        None => resolve_asset_sha256(&client, &repo, &tag, &asset_name, &req.accel).await?,
    };

    let stage_dir = std::env::temp_dir().join("zhuye-plugin-downloads");
    let _ = std::fs::create_dir_all(&stage_dir);
    let dest_archive = stage_dir.join(&asset_name);
    let _ = std::fs::remove_file(&dest_archive);
    let candidates = build_release_asset_candidates(&repo, &tag, &asset_name, &req.accel);

    let (used_mirror, actual_sha) = download_verified_file(
        &client,
        &candidates,
        &dest_archive,
        Some(&expected_sha),
        None,
        90,
        progress_tx,
    )
    .await
    .map_err(|msg| HostError { msg })?;

    let install_res = install_plugin_archive(
        agent,
        &dest_archive,
        "inline",
        zhuye_plugin::PluginScope::User,
        req.auto_enable,
    )
    .await;
    let _ = std::fs::remove_file(&dest_archive);
    let plugin_id = install_res?;

    Ok(PluginInstallOutcome {
        plugin_id,
        asset_name,
        used_mirror,
        sha256: actual_sha,
        enabled: req.auto_enable,
    })
}

pub(super) async fn resolve_asset_sha256(
    client: &reqwest::Client,
    repo: &str,
    tag: &str,
    asset_name: &str,
    accel: &DownloadAccelerationOptions,
) -> HostResult<String> {
    let sums_url = if tag == "latest" {
        github_latest_asset_url(repo, SHA256SUMS_FILENAME)
    } else {
        github_release_asset_url(repo, tag, SHA256SUMS_FILENAME)
    };
    let cands = resolve_github_candidates_with_mode(&sums_url, SHA256SUMS_FILENAME, None, accel);
    if let Ok((text, _)) = fetch_text_with_failover(client, &cands, SHA256SUMS_MAX_BYTES).await
        && let Some(hex) = parse_sha256sums(&text).get(asset_name).cloned()
    {
        return Ok(hex);
    }

    // 单插件独立热修发布附加 `<asset>.sha256` 单文件而非 `SHA256SUMS.txt` 时回退读取。
    let sidecar_name = format!("{asset_name}.sha256");
    let sidecar_url = if tag == "latest" {
        github_latest_asset_url(repo, &sidecar_name)
    } else {
        github_release_asset_url(repo, tag, &sidecar_name)
    };
    let sidecar_cands =
        resolve_github_candidates_with_mode(&sidecar_url, &sidecar_name, None, accel);
    match fetch_text_with_failover(client, &sidecar_cands, SHA256SUMS_MAX_BYTES).await {
        Ok((text, _)) => parse_sha256sums(&text)
            .get(asset_name)
            .cloned()
            .ok_or_else(|| HostError {
                msg: format!(
                    "{sidecar_name} 与 {SHA256SUMS_FILENAME} 均未包含 {asset_name} 校验和"
                ),
            }),
        Err(e) => Err(HostError {
            msg: format!(
                "拉取插件校验清单 {SHA256SUMS_FILENAME} / {sidecar_name} 失败（已拒绝无校验安装）: {e}"
            ),
        }),
    }
}

pub(crate) fn build_release_asset_candidates(
    repo: &str,
    tag: &str,
    asset_name: &str,
    accel: &DownloadAccelerationOptions,
) -> Vec<MirrorCandidate> {
    let gh_url = if tag == "latest" {
        github_latest_asset_url(repo, asset_name)
    } else {
        github_release_asset_url(repo, tag, asset_name)
    };
    resolve_github_candidates_with_mode(&gh_url, asset_name, None, accel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn make_valid_plugin_tar_gz(dir: &std::path::Path, name: &str) -> (Vec<u8>, String) {
        let src = dir.join(name);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("plugin.toml"),
            format!("name = \"{name}\"\nversion = \"0.1.0\"\n"),
        )
        .unwrap();
        let archive = dir.join(format!("{name}.tar.gz"));
        let status = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(dir)
            .arg(name)
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&archive).unwrap();
        let sha: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (bytes, sha)
    }

    #[tokio::test]
    async fn download_and_install_release_plugin_verifies_sha256_and_enables() {
        let agent = MinimalAgent::new_empty_isolated();
        let work = tempfile::tempdir().unwrap();
        let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "kms");
        let asset = "zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz".to_string();
        let sums = format!("{sha}  {asset}\n");

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/{SHA256SUMS_FILENAME}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(sums))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{asset}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;

        let outcome = download_and_install_release_plugin(
            &agent,
            PluginInstallRequest {
                plugin_name: "kms".into(),
                version: Some("0.1.0".into()),
                release_tag: Some("kms-v0.1.0".into()),
                asset_name: Some(asset.clone()),
                expected_sha256: None,
                auto_enable: true,
                accel: DownloadAccelerationOptions {
                    mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                    custom_mirror: Some(server.uri()),
                },
            },
            None,
        )
        .await
        .expect("release install should pass");

        assert_eq!(outcome.plugin_id, "kms@inline");
        assert_eq!(outcome.sha256, sha);
        assert!(outcome.enabled);

        let _ = crate::services::plugins::uninstall_plugin(
            &agent,
            "kms@inline",
            zhuye_plugin::PluginScope::User,
        )
        .await;
    }

    #[tokio::test]
    async fn resolves_single_plugin_sha256_sidecar_when_sha256sums_absent() {
        let Some(host_triple) = current_plugin_target_triple() else {
            return;
        };
        let agent = MinimalAgent::new_empty_isolated();
        let work = tempfile::tempdir().unwrap();
        let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "shell");
        let asset = format!("zhuye-plugin-shell-0.1.0-{host_triple}.tar.gz");
        let sidecar = format!("{asset}.sha256");

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/{SHA256SUMS_FILENAME}")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{sidecar}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{asset}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;

        let outcome = download_and_install_release_plugin(
            &agent,
            PluginInstallRequest {
                plugin_name: "shell".into(),
                version: Some("0.1.0".into()),
                release_tag: Some("shell-v0.1.0".into()),
                asset_name: Some(asset.clone()),
                expected_sha256: None,
                auto_enable: false,
                accel: DownloadAccelerationOptions {
                    mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                    custom_mirror: Some(server.uri()),
                },
            },
            None,
        )
        .await
        .expect("single-plugin .sha256 sidecar install should pass");

        assert_eq!(outcome.plugin_id, "shell@inline");
        assert_eq!(outcome.sha256, sha);
        assert!(!outcome.enabled);

        let _ = crate::services::plugins::uninstall_plugin(
            &agent,
            "shell@inline",
            zhuye_plugin::PluginScope::User,
        )
        .await;
    }

    #[tokio::test]
    async fn installs_dynamically_discovered_plugin_from_remote_index() {
        let Some(host_triple) = current_plugin_target_triple() else {
            return;
        };
        let agent = MinimalAgent::new_empty_isolated();
        let work = tempfile::tempdir().unwrap();
        let (bytes, sha) = make_valid_plugin_tar_gz(work.path(), "dynamic-ext");
        let ext = if host_triple.contains("windows") {
            "zip"
        } else {
            "tar.gz"
        };
        let asset = format!("zhuye-plugin-dynamic-ext-0.2.0-{host_triple}.{ext}");
        let index_json = format!(
            r#"{{
                "schema_version": 1,
                "repo": "Asketisch/ZhuYe-Plugins",
                "catalog_release_tag": "catalog",
                "plugins": [{{
                    "dir": "dynamic-ext",
                    "name": "dynamic-ext",
                    "version": "0.2.0",
                    "kind": "binary-release",
                    "hosts": ["desktop"],
                    "short_zh": "动态插件",
                    "release_tag": "dynamic-ext-v0.2.0",
                    "targets": ["{host_triple}"],
                    "has_zip": true
                }}]
            }}"#
        );
        let sums = format!("{sha}  {asset}\n");

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/plugins-index.json"))
            .respond_with(ResponseTemplate::new(200).set_body_string(index_json))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{SHA256SUMS_FILENAME}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(sums))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{asset}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;

        let outcome = download_and_install_release_plugin(
            &agent,
            PluginInstallRequest {
                plugin_name: "dynamic-ext".into(),
                version: None,
                release_tag: None,
                asset_name: None,
                expected_sha256: None,
                auto_enable: true,
                accel: DownloadAccelerationOptions {
                    mode: crate::domain::download_mirrors::MirrorMode::CustomOnly,
                    custom_mirror: Some(server.uri()),
                },
            },
            None,
        )
        .await
        .expect("dynamic plugin from plugins-index.json should install");

        assert_eq!(outcome.plugin_id, "dynamic-ext@inline");
        let _ = crate::services::plugins::uninstall_plugin(
            &agent,
            "dynamic-ext@inline",
            zhuye_plugin::PluginScope::User,
        )
        .await;
    }
}
