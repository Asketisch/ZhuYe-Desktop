//! `remote-connect` 扩展的 Release 预编包下载与本地源码/离线包安装实现（自 `remote_connect.rs` 拆分）。

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;
use zhuye_plugin::PluginScope;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, current_plugin_target_triple, github_latest_asset_url,
    github_release_asset_url, resolve_github_candidates_with_mode,
};
use crate::error::{HostError, HostResult};
use crate::remote_ext::{self, REMOTE_PLUGIN_NAME};
use crate::services::download::{
    DownloadProgress, build_download_client, download_verified_file, fetch_text_with_failover,
    global_accel_options,
};
use crate::state::MinimalAgent;

use super::marketplace_ops::{copy_executable, exe_file_name, install_plugin_archive};
use super::release_catalog::{
    SHA256SUMS_FILENAME, is_prebuilt_target_supported, parse_plugin_asset_name, parse_sha256sums,
};
use super::release_checksums::SHA256SUMS_MAX_BYTES;
use super::release_installer::{
    PluginInstallOutcome, build_release_asset_candidates, resolve_asset_sha256,
    verify_authoritative_sha256,
};
use super::remote_connect::{
    EMBEDDED_CMD_REMOTE, EMBEDDED_CMD_TAILSCALE, EMBEDDED_MCP_JSON, EMBEDDED_PLUGIN_TOML,
    EMBEDDED_SKILL_MD, SIDE_BIN_NAME, default_remote_asset_name, discover_prebuilt_remote_bin,
    effective_remote_repo_and_tag, find_workspace_root, manifest_meta,
    sync_remote_connect_config_from_plugin,
};

fn host_err(msg: impl std::fmt::Display) -> HostError {
    HostError {
        msg: msg.to_string(),
    }
}

struct RemoteAssetQuery<'a> {
    repo: &'a str,
    tag: &'a str,
    asset_name: &'a str,
    expected_ver: &'a str,
    target_triple: &'a str,
    using_default_latest: bool,
}

/// 当默认追踪 `latest` 通道时，先核对 `SHA256SUMS.txt` 是否包含目标桌面版本资产（H3），
/// 并始终以官方清单摘要作为唯一权威来源（M10）。
async fn resolve_remote_asset_sha256_checked(
    client: &reqwest::Client,
    q: &RemoteAssetQuery<'_>,
    accel: &DownloadAccelerationOptions,
) -> HostResult<String> {
    if q.using_default_latest {
        let sums_url = if q.tag == "latest" {
            github_latest_asset_url(q.repo, SHA256SUMS_FILENAME)
        } else {
            github_release_asset_url(q.repo, q.tag, SHA256SUMS_FILENAME)
        };
        let direct_accel = super::release_checksums::checksum_accel(accel);
        let cands = resolve_github_candidates_with_mode(
            &sums_url,
            SHA256SUMS_FILENAME,
            None,
            &direct_accel,
        );
        if let Ok((text, _)) = fetch_text_with_failover(client, &cands, SHA256SUMS_MAX_BYTES).await
        {
            let sums = parse_sha256sums(&text);
            if let Some(hex) = sums.get(q.asset_name).cloned() {
                return Ok(hex);
            }
            // `SHA256SUMS.txt` 解析为 HashMap，键序不稳定；必须按最高语义版本选取，
            // 否则同平台多版本并存时提示的“最新发布版本”会随机漂移。
            let published_ver = sums
                .keys()
                .filter_map(|k| parse_plugin_asset_name(k))
                .filter(|(name, _, triple, _)| {
                    *name == REMOTE_PLUGIN_NAME && *triple == q.target_triple
                })
                .map(|(_, ver, _, _)| ver)
                .max_by(
                    |a, b| match (semver::Version::parse(a), semver::Version::parse(b)) {
                        (Ok(va), Ok(vb)) => va.cmp(&vb),
                        _ => a.cmp(b),
                    },
                );
            let detail = match published_ver {
                Some(v) => format!("（当前 {} 最新发布版本为 v{v}）", q.tag),
                None => String::new(),
            };
            return Err(host_err(format!(
                "remote-connect 扩展 v{} 尚未在 {} ({}) 发布预编扩展包 {}{detail}；请等待正式 Release 发布或改用本地源码/构建安装",
                q.expected_ver, q.repo, q.tag, q.asset_name
            )));
        }
    }
    resolve_asset_sha256(client, q.repo, q.tag, q.asset_name, accel).await
}

/// 从 GitHub Release（自动走 `gh-proxy.com` 镜像故障转移与 SHA-256 校验）下载安装 `remote-connect`。
#[allow(clippy::too_many_arguments)]
pub async fn download_and_install_remote_connect(
    agent: &MinimalAgent,
    version_opt: Option<String>,
    release_tag_opt: Option<String>,
    asset_name_opt: Option<String>,
    expected_sha_opt: Option<String>,
    auto_enable: bool,
    accel_opt: Option<DownloadAccelerationOptions>,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> HostResult<PluginInstallOutcome> {
    let (default_ver, _) = manifest_meta();
    let (repo, tag) = effective_remote_repo_and_tag(release_tag_opt.as_deref());
    if !super::release_checksums::is_safe_github_repo(&repo)
        || !super::release_checksums::is_safe_release_tag(&tag)
    {
        return Err(host_err(format!("非法的扩展仓库或标签: {repo} / {tag}")));
    }
    let accel = accel_opt.unwrap_or_else(global_accel_options);
    let target_triple = current_plugin_target_triple().ok_or_else(|| {
        host_err(format!(
            "当前系统架构 ({}/{}) 暂不提供官方预编 remote-connect 扩展，请从源码构建安装",
            std::env::consts::OS,
            std::env::consts::ARCH,
        ))
    })?;
    if !is_prebuilt_target_supported(Some(target_triple)) {
        return Err(host_err(format!(
            "当前平台 ({target_triple}) 暂不支持预编 remote-connect 包"
        )));
    }

    let explicit_ver = version_opt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let explicit_asset = asset_name_opt
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let using_default_latest =
        tag == "latest" && explicit_ver.is_none() && explicit_asset.is_none();
    let ver = explicit_ver.unwrap_or(&default_ver);
    let asset_name =
        explicit_asset.unwrap_or_else(|| default_remote_asset_name(ver, target_triple));
    if !super::release_checksums::is_safe_asset_name(&asset_name) {
        return Err(host_err(format!("非法的扩展归档文件名: {asset_name:?}")));
    }

    let client = build_download_client().map_err(host_err)?;
    let query = RemoteAssetQuery {
        repo: &repo,
        tag: &tag,
        asset_name: &asset_name,
        expected_ver: ver,
        target_triple,
        using_default_latest,
    };
    let authoritative_sha = resolve_remote_asset_sha256_checked(&client, &query, &accel).await?;
    let expected_sha = verify_authoritative_sha256(authoritative_sha, expected_sha_opt.as_deref())?;
    let cands = build_release_asset_candidates(&repo, &tag, &asset_name, &accel);
    let stage_root = zhuye_config::paths::data_path_or_relative(&["cache", "plugin-downloads"])
        .join(uuid::Uuid::new_v4().to_string());
    let _ = std::fs::create_dir_all(&stage_root);
    let dest_archive = stage_root.join(&asset_name);

    let (used_mirror, actual_sha) = match download_verified_file(
        &client,
        &cands,
        &dest_archive,
        Some(&expected_sha),
        None,
        120,
        progress_tx,
    )
    .await
    {
        Ok(res) => res,
        Err(msg) => {
            let _ = std::fs::remove_dir_all(&stage_root);
            return Err(host_err(msg));
        }
    };

    let install_res = install_plugin_archive(
        agent,
        &dest_archive,
        "inline",
        PluginScope::User,
        auto_enable,
    )
    .await;
    let _ = std::fs::remove_dir_all(&stage_root);
    let plugin_id = install_res?;
    if auto_enable {
        sync_remote_connect_config_from_plugin(agent);
        let _ = remote_ext::sync_extension_state(agent).await;
    }

    Ok(PluginInstallOutcome {
        plugin_id,
        asset_name,
        used_mirror,
        sha256: actual_sha,
        enabled: auto_enable,
    })
}

/// 从本地源码编译产物、本机二进制目录或离线归档包安装 `remote-connect` 扩展。
pub async fn install_remote_connect_local(
    agent: &MinimalAgent,
    source_path: Option<&Path>,
    auto_enable: bool,
) -> HostResult<String> {
    if let Some(src) = source_path {
        let lower = src
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if lower.ends_with(".tar.gz")
            || lower.ends_with(".tgz")
            || lower.ends_with(".zip")
            || src.join("plugin.toml").is_file()
            || src.join(".claude-plugin/plugin.json").is_file()
        {
            let id = install_plugin_archive(agent, src, "inline", PluginScope::User, auto_enable)
                .await?;
            if auto_enable {
                sync_remote_connect_config_from_plugin(agent);
                let _ = remote_ext::sync_extension_state(agent).await;
            }
            return Ok(id);
        }
        let exe_path = if src.is_file() {
            src.to_path_buf()
        } else {
            let cand = src.join(exe_file_name(SIDE_BIN_NAME));
            if !cand.is_file() {
                return Err(host_err(format!(
                    "在 {} 未找到 {} 或插件清单",
                    src.display(),
                    exe_file_name(SIDE_BIN_NAME)
                )));
            }
            cand
        };
        return stage_and_install_binary(agent, &exe_path, auto_enable).await;
    }

    let bin = match discover_prebuilt_remote_bin(agent) {
        Some(p) => p,
        None if source_build_allowed() => build_remote_host_from_source(agent).await?,
        None => {
            return Err(host_err(
                "未找到预编译 zhuye-remote-host 二进制。请下载或导入带 zhuye-remote-host 的 remote-connect 扩展包；若处于离线开发环境需本地编译，请设置 ZHUYE_ALLOW_SOURCE_BUILD_REMOTE_HOST=1 后重试。",
            ));
        }
    };
    stage_and_install_binary(agent, &bin, auto_enable).await
}

/// 默认禁用进程内静默 `cargo build --release`，仅显式环境变量放行开发态源码构建。
fn source_build_allowed() -> bool {
    source_build_allowed_from_val(
        std::env::var("ZHUYE_ALLOW_SOURCE_BUILD_REMOTE_HOST")
            .ok()
            .as_deref(),
    )
}

fn source_build_allowed_from_val(val: Option<&str>) -> bool {
    matches!(
        val.map(str::trim),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

async fn build_remote_host_from_source(agent: &MinimalAgent) -> HostResult<PathBuf> {
    let root = find_workspace_root(agent).ok_or_else(|| {
        host_err("未找到预编译 zhuye-remote-host 与源码工程（crates/remote-host/Cargo.toml）")
    })?;
    let mut cmd = tokio::process::Command::new("cargo");
    cmd.arg("build")
        .arg("--release")
        .arg("-p")
        .arg("remote-host")
        .current_dir(&root)
        .kill_on_drop(true);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    let output = tokio::time::timeout(std::time::Duration::from_secs(600), cmd.output())
        .await
        .map_err(|_| host_err("构建 remote-host 超时（超过 600s）"))?
        .map_err(|e| host_err(format!("执行 cargo build -p remote-host 失败: {e}")))?;
    if !output.status.success() {
        return Err(host_err(format!(
            "构建 remote-host 失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let built = root
        .join("target/release")
        .join(exe_file_name(SIDE_BIN_NAME));
    if !built.is_file() {
        return Err(host_err(format!(
            "cargo build 完成但未找到产物 {}",
            built.display()
        )));
    }
    Ok(built)
}

async fn stage_and_install_binary(
    agent: &MinimalAgent,
    sidecar_bin: &Path,
    auto_enable: bool,
) -> HostResult<String> {
    let stage = tempfile::tempdir().map_err(|e| host_err(format!("创建暂存目录失败: {e}")))?;
    let root = stage.path().join(REMOTE_PLUGIN_NAME);
    std::fs::create_dir_all(root.join("commands")).map_err(host_err)?;
    std::fs::create_dir_all(root.join("skills/remote-connect")).map_err(host_err)?;
    for (rel, body) in [
        ("plugin.toml", EMBEDDED_PLUGIN_TOML),
        (".mcp.json", EMBEDDED_MCP_JSON),
        ("commands/tailscale.md", EMBEDDED_CMD_TAILSCALE),
        ("commands/remote.md", EMBEDDED_CMD_REMOTE),
        ("skills/remote-connect/SKILL.md", EMBEDDED_SKILL_MD),
    ] {
        std::fs::write(root.join(rel), body)
            .map_err(|e| host_err(format!("写入 {rel} 失败: {e}")))?;
    }

    let bin_dir = match current_plugin_target_triple() {
        Some(triple) => root.join("bin").join(triple),
        None => root.join("bin"),
    };
    copy_executable(sidecar_bin, &bin_dir.join(exe_file_name(SIDE_BIN_NAME)))?;

    let id = install_plugin_archive(agent, &root, "inline", PluginScope::User, auto_enable).await?;
    if auto_enable {
        sync_remote_connect_config_from_plugin(agent);
        let _ = remote_ext::sync_extension_state(agent).await;
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::source_build_allowed_from_val;

    #[test]
    fn remote_host_source_build_requires_explicit_opt_in() {
        assert!(!source_build_allowed_from_val(None));
        assert!(!source_build_allowed_from_val(Some("")));
        assert!(!source_build_allowed_from_val(Some("0")));
        assert!(!source_build_allowed_from_val(Some("false")));
        assert!(source_build_allowed_from_val(Some("1")));
        assert!(source_build_allowed_from_val(Some("true")));
        assert!(source_build_allowed_from_val(Some("YES")));
    }
}
