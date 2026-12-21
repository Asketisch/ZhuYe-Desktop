//! `remote-connect` 独立远程连接扩展（Tailscale P2P + SSH Sidecar）状态查询、加速下载与本地源码安装服务。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use zhuye_plugin::manifest::PluginManifest;
use zhuye_plugin::{PluginId, PluginScope};
use zhuye_remote_ipc::TailscaleTrustMode;

use crate::domain::download_mirrors::{DownloadAccelerationOptions, current_plugin_target_triple};
use crate::error::{HostError, HostResult};
use crate::remote_ext::{self, REMOTE_PLUGIN_NAME};
use crate::services::download::{
    DownloadProgress, build_download_client, download_verified_file, global_accel_options,
};
use crate::state::MinimalAgent;

use super::bundled_catalog::lookup_plugin_config_value;
use super::load_plugin_manager;
use super::marketplace_ops::{copy_executable, exe_file_name, install_plugin_archive};
use super::release_catalog::is_prebuilt_target_supported;
use super::release_installer::{
    PluginInstallOutcome, build_release_asset_candidates, resolve_asset_sha256,
};

pub const DEFAULT_REMOTE_PLUGIN_REPO: &str = "Asketisch/ZhuYe-Desktop";
pub const REMOTE_PLUGIN_REPO_ENV: &str = "ZHUYE_REMOTE_PLUGIN_REPO";
pub const REMOTE_PLUGIN_TAG_ENV: &str = "ZHUYE_REMOTE_PLUGIN_TAG";
const SIDE_BIN_NAME: &str = "zhuye-remote-host";

const EMBEDDED_PLUGIN_TOML: &str =
    include_str!("../../../../../plugins/remote-connect/plugin.toml");
const EMBEDDED_MCP_JSON: &str = include_str!("../../../../../plugins/remote-connect/.mcp.json");
const EMBEDDED_CMD_TAILSCALE: &str =
    include_str!("../../../../../plugins/remote-connect/commands/tailscale.md");
const EMBEDDED_CMD_REMOTE: &str =
    include_str!("../../../../../plugins/remote-connect/commands/remote.md");
const EMBEDDED_SKILL_MD: &str =
    include_str!("../../../../../plugins/remote-connect/skills/remote-connect/SKILL.md");

/// `remote-connect` 可选扩展的安装、启用与 Sidecar 运行态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConnectStatusSnapshot {
    pub version: String,
    pub description: String,
    pub capabilities: String,
    pub installed_id: Option<String>,
    pub installed_version: Option<String>,
    pub enabled: bool,
    pub install_path: Option<String>,
    pub sidecar_running: bool,
    pub sidecar_bin_path: Option<String>,
    pub status_port: Option<u16>,
    pub target_triple: Option<String>,
    pub platform_supported: bool,
    pub source_build_available: bool,
    pub prebuilt_bin_path: Option<String>,
    pub status_message: String,
}

fn host_err(msg: impl std::fmt::Display) -> HostError {
    HostError {
        msg: msg.to_string(),
    }
}

fn manifest_meta() -> (String, String) {
    let fallback_desc = "Tailscale P2P 同账号共享工作区与 SSH 远端接入扩展".to_string();
    toml::from_str::<PluginManifest>(EMBEDDED_PLUGIN_TOML)
        .map(|m| {
            let ver = m
                .version
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
            let desc = m
                .description
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| fallback_desc.clone());
            (ver, desc)
        })
        .unwrap_or_else(|_| (env!("CARGO_PKG_VERSION").to_string(), fallback_desc))
}

fn effective_remote_repo_and_tag(explicit_tag: Option<&str>) -> (String, String) {
    let repo = std::env::var(REMOTE_PLUGIN_REPO_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_REMOTE_PLUGIN_REPO.to_string());
    let tag = explicit_tag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var(REMOTE_PLUGIN_TAG_ENV)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "latest".to_string());
    (repo, tag)
}

fn default_remote_asset_name(version: &str, triple: &str) -> String {
    let ext = if triple.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("zhuye-plugin-remote-connect-{version}-{triple}.{ext}")
}

fn find_workspace_root(agent: &MinimalAgent) -> Option<PathBuf> {
    let mut cands = Vec::new();
    let ws = agent.workspace();
    if !ws.as_os_str().is_empty() {
        cands.push(ws);
    }
    if let Ok(cwd) = std::env::current_dir() {
        cands.extend(cwd.ancestors().take(4).map(Path::to_path_buf));
    }
    if let Ok(exe) = std::env::current_exe() {
        cands.extend(exe.ancestors().take(6).map(Path::to_path_buf));
    }
    cands.into_iter().find(|root| {
        root.join("crates/remote-host/Cargo.toml").is_file() && root.join("Cargo.toml").is_file()
    })
}

fn discover_prebuilt_remote_bin(agent: &MinimalAgent) -> Option<PathBuf> {
    let exe = exe_file_name(SIDE_BIN_NAME);
    let mut cands = Vec::new();
    if let Some(p) = std::env::var_os(remote_ext::REMOTE_HOST_BIN_ENV).filter(|v| !v.is_empty()) {
        cands.push(PathBuf::from(p));
    }
    if let Ok(cur) = std::env::current_exe()
        && let Some(dir) = cur.parent()
    {
        cands.push(dir.join(&exe));
        if let Some(p) = dir.parent() {
            cands.push(p.join(&exe));
        }
    }
    if let Some(root) = find_workspace_root(agent) {
        cands.push(root.join("target/release").join(&exe));
        cands.push(root.join("target/debug").join(&exe));
    }
    cands.into_iter().find(|p| p.is_file())
}

/// 查询 `remote-connect` 可选扩展安装、启用与 Sidecar 健康状态。
pub async fn remote_connect_status(agent: &MinimalAgent) -> RemoteConnectStatusSnapshot {
    let (version, description) = manifest_meta();
    let cfg = agent.inner.cfg.read().clone();
    let enabled_set: std::collections::HashSet<String> = cfg
        .plugins
        .enabled_plugins
        .iter()
        .filter_map(|id| PluginId::parse_user_input(id).ok().map(|p| p.to_string()))
        .collect();
    let installed_entry = load_plugin_manager().ok().and_then(|mgr| {
        mgr.list_with_enabled(&enabled_set)
            .into_iter()
            .find(|(id, _, _)| id.name() == REMOTE_PLUGIN_NAME)
            .map(|(id, entry, en)| (id.as_str().to_string(), entry, en))
    });

    let health = remote_ext::extension_health(agent).await;
    let triple = current_plugin_target_triple().map(str::to_string);
    let prebuilt = discover_prebuilt_remote_bin(agent);

    RemoteConnectStatusSnapshot {
        version,
        description,
        capabilities: "Sidecar + MCP + Skill + /remote /tailscale".to_string(),
        installed_id: installed_entry.as_ref().map(|(id, _, _)| id.clone()),
        installed_version: installed_entry.as_ref().map(|(_, e, _)| e.version.clone()),
        enabled: health.enabled,
        install_path: installed_entry
            .as_ref()
            .map(|(_, e, _)| e.install_path.display().to_string()),
        sidecar_running: health.running,
        sidecar_bin_path: health.bin_path,
        status_port: health.status_port,
        platform_supported: is_prebuilt_target_supported(triple.as_deref()),
        target_triple: triple,
        source_build_available: find_workspace_root(agent).is_some() || prebuilt.is_some(),
        prebuilt_bin_path: prebuilt.map(|p| p.display().to_string()),
        status_message: health.message.unwrap_or_default(),
    }
}

/// 校验 `[plugins.config.remote-connect]` 表单输入字段。
pub(crate) fn validate_remote_connect_user_config(values: &Value) -> HostResult<Value> {
    let mut normalized = values.clone();
    let Some(obj) = normalized.as_object_mut() else {
        return Err(host_err("remote-connect config must be a JSON object"));
    };
    if let Some(port_val) = obj.get("listen_port") {
        let port = port_val
            .as_u64()
            .ok_or_else(|| host_err("listen_port 必须为整数"))?;
        if !(1024..=65535).contains(&port) {
            return Err(host_err("listen_port 必须在 1024..=65535 之间"));
        }
    }
    if let Some(raw_mode) = obj.get("trust_mode").and_then(Value::as_str) {
        let canonical = match raw_mode.trim().to_ascii_lowercase().as_str() {
            "same-user-auto" | "same_user_auto" => "same-user-auto",
            "same-user-plus-token" | "same_user_plus_token" => "same-user-plus-token",
            "token-only" | "token_only" => "token-only",
            other => {
                return Err(host_err(format!(
                    "无效的 trust_mode: {other}（支持 same-user-auto / same-user-plus-token / token-only）"
                )));
            }
        };
        obj.insert("trust_mode".into(), Value::String(canonical.into()));
    }
    if let Some(peers) = obj.get("manual_peers").and_then(Value::as_str) {
        obj.insert("manual_peers".into(), Value::String(peers.trim().into()));
    }
    Ok(normalized)
}

/// 将 `user_config` JSON 字段叠加同步到 `RemoteConfig` 并落盘 `$ZHUYE_HOME/remote.toml`。
pub(crate) fn sync_remote_config_from_plugin_values(agent: &MinimalAgent, values: &Value) {
    let Some(obj) = values.as_object() else {
        return;
    };
    let mut cfg = agent.remote_config();
    if let Some(v) = obj.get("share_workspaces").and_then(Value::as_bool) {
        cfg.share_workspaces = v;
    }
    if let Some(v) = obj.get("auto_start_daemon").and_then(Value::as_bool) {
        cfg.auto_start_daemon = v;
    }
    if let Some(v) = obj.get("enable_mobile_web").and_then(Value::as_bool) {
        cfg.enable_mobile_web = v;
    }
    if let Some(v) = obj.get("listen_port").and_then(Value::as_u64)
        && (1024..=65535).contains(&v)
    {
        cfg.port = v as u16;
    }
    if let Some(v) = obj.get("trust_mode").and_then(Value::as_str) {
        cfg.trust_mode = match v.trim().to_ascii_lowercase().as_str() {
            "token-only" | "token_only" => TailscaleTrustMode::TokenOnly,
            "same-user-plus-token" | "same_user_plus_token" => {
                TailscaleTrustMode::SameUserPlusToken
            }
            _ => TailscaleTrustMode::SameUserAuto,
        };
    }
    if let Some(v) = obj.get("allow_remote_write").and_then(Value::as_bool) {
        cfg.allow_remote_write = v;
    }
    if let Some(v) = obj.get("local_cli_pin_submodule").and_then(Value::as_bool) {
        cfg.local_cli_pin_submodule = v;
    }
    if let Some(v) = obj.get("manual_peers").and_then(Value::as_str) {
        cfg.manual_peers = v.trim().to_string();
    }
    let _ = agent.set_remote_config(cfg);
}

/// 从已配置的 `[plugins.config.remote-connect]` 同步到 `RemoteConfig`。
pub(crate) fn sync_remote_connect_config_from_plugin(agent: &MinimalAgent) {
    let raw = {
        let cfg = agent.inner.cfg.read();
        lookup_plugin_config_value(&cfg.plugins.config, "remote-connect@inline")
            .or_else(|| lookup_plugin_config_value(&cfg.plugins.config, "remote-connect@local"))
            .or_else(|| lookup_plugin_config_value(&cfg.plugins.config, REMOTE_PLUGIN_NAME))
    };
    if let Some(val) = raw {
        sync_remote_config_from_plugin_values(agent, &val);
    }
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

    let ver = version_opt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_ver);
    let asset_name = asset_name_opt
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_remote_asset_name(ver, target_triple));
    if asset_name.is_empty()
        || asset_name == "."
        || asset_name == ".."
        || asset_name.contains(['/', '\\', '\0'])
    {
        return Err(host_err(format!("非法的扩展归档文件名: {asset_name:?}")));
    }

    let client = build_download_client().map_err(host_err)?;
    let expected_sha = match expected_sha_opt.filter(|s| s.len() == 64) {
        Some(s) => s,
        None => resolve_asset_sha256(&client, &repo, &tag, &asset_name, &accel).await?,
    };
    let cands = build_release_asset_candidates(&repo, &tag, &asset_name, &accel);
    let download_dir = zhuye_config::paths::data_path_or_relative(&["cache", "plugin-downloads"]);
    let dest_archive = download_dir.join(&asset_name);

    let (used_mirror, actual_sha) = download_verified_file(
        &client,
        &cands,
        &dest_archive,
        Some(&expected_sha),
        None,
        120,
        progress_tx,
    )
    .await
    .map_err(host_err)?;

    let install_res = install_plugin_archive(
        agent,
        &dest_archive,
        "inline",
        PluginScope::User,
        auto_enable,
    )
    .await;
    let _ = std::fs::remove_file(&dest_archive);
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
        None => build_remote_host_from_source(agent).await?,
    };
    stage_and_install_binary(agent, &bin, auto_enable).await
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
        .current_dir(&root);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    let output = cmd
        .output()
        .await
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
