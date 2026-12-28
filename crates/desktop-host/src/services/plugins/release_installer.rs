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
    let allow_unsigned_bypass = super::release_checksums::allow_unsigned_index();
    if allow_unsigned_bypass && req.release_tag.is_some() && req.asset_name.is_some() {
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

/// 校验可选调用方 SHA-256（须为 64 位十六进制）并与官方 Release 清单摘要执行交叉核验。
pub(super) fn verify_authoritative_sha256(
    authoritative_hex: String,
    caller_expected: Option<&str>,
) -> HostResult<String> {
    if let Some(raw) = caller_expected.map(str::trim).filter(|s| !s.is_empty()) {
        let normalized = raw.to_ascii_lowercase();
        if normalized.len() != 64 || !normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HostError {
                msg: format!("非法的期望 SHA-256 摘要格式（须为 64 位十六进制）: {raw}"),
            });
        }
        if normalized != authoritative_hex {
            return Err(HostError {
                msg: format!(
                    "调用方期望 SHA-256 ({normalized}) 与官方 Release 校验清单 ({authoritative_hex}) 不一致，已拒绝安装"
                ),
            });
        }
    }
    Ok(authoritative_hex)
}

/// 从 GitHub Releases（自动走镜像故障转移链）下载、校验并安装指定官方插件。
pub async fn download_and_install_release_plugin(
    agent: &MinimalAgent,
    req: PluginInstallRequest,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> HostResult<PluginInstallOutcome> {
    let plugin_name = req.plugin_name.trim();
    let (repo, env_tag) = effective_plugin_repo_and_tag();
    if !super::release_checksums::is_safe_github_repo(&repo) {
        return Err(HostError {
            msg: format!("非法的插件仓库标识: {repo:?}"),
        });
    }
    let spec = resolve_spec_for_install(plugin_name, &repo, &req).await?;
    let tag = req
        .release_tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(env_tag)
        .unwrap_or_else(|| spec.release_tag.clone());
    if !super::release_checksums::is_safe_release_tag(&tag) {
        return Err(HostError {
            msg: format!("非法的插件 release_tag: {tag:?}"),
        });
    }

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
    if !super::release_checksums::is_safe_asset_name(&asset_name) {
        return Err(HostError {
            msg: format!("非法的插件归档文件名: {asset_name:?}"),
        });
    }

    let client = build_download_client().map_err(|msg| HostError { msg })?;
    let authoritative_sha =
        resolve_asset_sha256(&client, &repo, &tag, &asset_name, &req.accel).await?;
    let expected_sha =
        verify_authoritative_sha256(authoritative_sha, req.expected_sha256.as_deref())?;

    let stage_root = zhuye_config::paths::data_path_or_relative(&["cache", "plugin-downloads"])
        .join(uuid::Uuid::new_v4().to_string());
    let _ = std::fs::create_dir_all(&stage_root);
    let dest_archive = stage_root.join(&asset_name);
    let candidates = build_release_asset_candidates(&repo, &tag, &asset_name, &req.accel);

    let (used_mirror, actual_sha) = match download_verified_file(
        &client,
        &candidates,
        &dest_archive,
        Some(&expected_sha),
        None,
        90,
        progress_tx,
    )
    .await
    {
        Ok(res) => res,
        Err(msg) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            return Err(HostError { msg });
        }
    };

    let install_res = install_plugin_archive(
        agent,
        &dest_archive,
        "inline",
        zhuye_plugin::PluginScope::User,
        req.auto_enable,
    )
    .await;
    let _ = std::fs::remove_dir_all(&stage_root);
    let plugin_id = install_res?;
    // 记录已验证归档的 SHA-256 存证，供 DevTools 与信任评级核验。
    // `installed_plugins.json` 的读改写必须持插件磁盘锁:原子落盘共用固定的 `.tmp`
    // 文件名,无锁保存会把并行安装 / 卸载正在落盘的临时文件改名带走,对方随即以
    // 「状态文件 IO 失败」告败。
    if let Ok(pid) = zhuye_plugin::PluginId::parse_user_input(&plugin_id) {
        let _disk = super::plugin_disk_lock().await?;
        let mut mgr = super::load_plugin_manager()?;
        mgr.record_checksum(&pid, zhuye_plugin::PluginScope::User, &actual_sha)
            .map_err(|e| HostError {
                msg: format!("记录插件校验和失败: {e}"),
            })?;
        mgr.save().map_err(|e| HostError {
            msg: format!("保存插件校验和状态失败: {e}"),
        })?;
    }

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
    // 修复原因/依据：校验清单优先直连 GitHub 官方源，避免第三方镜像同时篡改归档与 SHA256SUMS。
    let direct_accel = super::release_checksums::checksum_accel(accel);
    let cands =
        resolve_github_candidates_with_mode(&sums_url, SHA256SUMS_FILENAME, None, &direct_accel);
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
        resolve_github_candidates_with_mode(&sidecar_url, &sidecar_name, None, &direct_accel);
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
#[path = "release_installer_tests.rs"]
mod tests;
