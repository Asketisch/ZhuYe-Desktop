//! 远端 `zhuye` 安装桌面端 `gh-proxy.com` 中继兜底与 submodule 版本锁定资产解析。
//!
//! 优先按 `zhuye-agent/Cargo.toml` 锁定的标签（如 `v0.1.27`）经 `gh-proxy.com`
//! 下载并校验 SHA-256，在标签尚未发布时回退 `releases/latest`；支持 Linux `.tar.gz`、
//! macOS `.dmg`（桌面端为 macOS 时预打包为 `.tar.gz` 免远端挂载）与 Windows `.zip`。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_api_candidates_with_mode, resolve_github_candidates_with_mode,
};
use crate::domain::submodule_cli::{
    CliArchiveKind, CliPinPolicy, CliTargetPlatform, UPSTREAM_CLI_REPO as SUBMODULE_REPO,
    select_cli_asset_from_sums, upstream_submodule_tag, upstream_submodule_version,
};
use crate::services::download::{
    build_download_client, download_verified_file, fetch_text_with_failover, sha256_file,
};
use crate::services::plugins::release_catalog::parse_sha256sums;

use super::RemoteHost;
use super::bootstrap_win::{probe_windows_remote_platform, stream_windows_zip_over_ssh};
use super::cli_archive::maybe_repack_darwin_dmg_to_targz;
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{SshCommandOpts, prepare_ssh_command_with_opts, spawn_error_message};

/// 上游 ZhuYe CLI GitHub 仓库。
pub const UPSTREAM_CLI_REPO: &str = SUBMODULE_REPO;
const SHA256SUMS_FILE: &str = "SHA256SUMS.txt";
const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;
const API_MAX_BYTES: usize = 512 * 1024;

/// 归一化后的远端平台与架构描述（复用 `domain::submodule_cli::CliTargetPlatform`）。
pub type RemotePlatform = CliTargetPlatform;

/// SSH 远程会话建连阶段状态（供弹窗与控制页实时展示自动安装、版本升级与配置同步进度）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum RemoteConnectStage {
    /// 正在建立 SSH 连接并准备远端工作区。
    Connecting,
    /// 远端未找到 `zhuye`，正在通过 `gh-proxy.com` 加速下载并安装。
    InstallingCli { relay: bool },
    /// 远端 `zhuye` 版本与 submodule 不一致，正在通过 `gh-proxy.com` 自动升级。
    UpgradingCli {
        from_version: String,
        to_version: String,
        relay: bool,
    },
    /// 远端 `zhuye` 安装或升级完成。
    InstalledCli { version: String },
    /// 正在同步本地模型组与加密凭据。
    SyncingConfig,
    /// 正在远端启动 `zhuye serve` 并等待握手。
    StartingServe,
}

/// 解析 `uname -s; uname -m` 输出为受支持的目标平台；不支持时返回约定退出码 `4`/`5`。
pub fn parse_remote_platform(stdout: &str) -> Result<RemotePlatform, (Option<i32>, String)> {
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let os_raw = lines.next().unwrap_or("");
    let arch_raw = lines.next().unwrap_or("");
    CliTargetPlatform::from_uname(os_raw, arch_raw)
}

/// 判定建连/同步错误信息是否源自远端缺失 `zhuye` 可执行文件。
pub fn is_zhuye_not_found_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    if lower.contains("permission denied")
        || lower.contains("authentication failed")
        || lower.contains("host_key_untrusted")
        || lower.contains("安全告警")
    {
        return false;
    }
    lower.contains("zhuye: not found")
        || lower.contains("zhuye: command not found")
        || lower.contains("command not found: zhuye")
        || lower.contains("exec: zhuye:")
        || (lower.contains("zhuye")
            && (lower.contains("not found")
                || lower.contains("no such file")
                || lower.contains("未找到命令")
                || lower.contains("找不到文件")
                || lower.contains("is not recognized")))
        || lower.contains("退出码 some(127)")
        || lower.contains("exit code 127")
}

/// 从 `SHA256SUMS.txt` 提取匹配远端平台的主 CLI 包文件名与 SHA-256。
pub fn parse_cli_asset_from_sha256sums(
    sums_text: &str,
    platform: &RemotePlatform,
) -> Option<(String, String)> {
    let parsed = parse_sha256sums(sums_text);
    select_cli_asset_from_sums(
        parsed.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        platform,
    )
    .map(|(name, sha, _)| (name, sha))
}

/// 按版本锁定策略解析待下载的上游 CLI 资产 `(filename, tag_opt, expected_sha)`。
pub async fn resolve_remote_cli_asset_with_policy(
    client: &reqwest::Client,
    repo: &str,
    platform: &RemotePlatform,
    accel: &DownloadAccelerationOptions,
    pin_policy: CliPinPolicy,
) -> Result<(String, Option<String>, Option<String>), String> {
    let pinned_tag = upstream_submodule_tag();
    if matches!(
        pin_policy,
        CliPinPolicy::SubmodulePinned | CliPinPolicy::SubmoduleStrict
    ) {
        let tag_sums_url = github_release_asset_url(repo, pinned_tag, SHA256SUMS_FILE);
        let tag_cands =
            resolve_github_candidates_with_mode(&tag_sums_url, SHA256SUMS_FILE, None, accel);
        if let Ok((text, _)) =
            fetch_text_with_failover(client, &tag_cands, SHA256SUMS_MAX_BYTES).await
            && let Some((asset, sha)) = parse_cli_asset_from_sha256sums(&text, platform)
        {
            return Ok((asset, Some(pinned_tag.to_string()), Some(sha)));
        }
        if pin_policy == CliPinPolicy::SubmoduleStrict {
            let asset = platform.default_asset_name(upstream_submodule_version());
            return Ok((asset, Some(pinned_tag.to_string()), None));
        }
    }

    let sums_url = github_latest_asset_url(repo, SHA256SUMS_FILE);
    let sums_cands = resolve_github_candidates_with_mode(&sums_url, SHA256SUMS_FILE, None, accel);
    if let Ok((text, _)) = fetch_text_with_failover(client, &sums_cands, SHA256SUMS_MAX_BYTES).await
        && let Some((asset, sha)) = parse_cli_asset_from_sha256sums(&text, platform)
    {
        return Ok((asset, None, Some(sha)));
    }

    let api_url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        repo.trim().trim_matches('/')
    );
    let api_cands = resolve_github_api_candidates_with_mode(&api_url, accel);
    let (body, _) = fetch_text_with_failover(client, &api_cands, API_MAX_BYTES)
        .await
        .map_err(|e| format!("无法获取上游 {repo} 最新版本信息: {e}"))?;
    let val: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("解析上游 Release JSON 失败: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "上游 Release JSON 缺少 tag_name 字段".to_string())?
        .to_string();
    let asset = platform.default_asset_name(&tag);
    Ok((asset, Some(tag), None))
}

/// 在桌面宿主机经 `gh-proxy.com`（遵循 `accel`）下载并校验目标平台 CLI 包，返回本地缓存路径、命中源与是否 DMG。
#[cfg(test)]
pub async fn download_cli_asset_with_cache(
    repo: &str,
    platform: &RemotePlatform,
    accel: &DownloadAccelerationOptions,
    cache_dir: &Path,
) -> Result<(PathBuf, String, bool), String> {
    let (path, mirror, kind) = download_cli_asset_with_policy(
        repo,
        platform,
        accel,
        cache_dir,
        CliPinPolicy::SubmodulePinned,
    )
    .await?;
    Ok((path, mirror, kind == CliArchiveKind::Dmg))
}

/// 按版本策略在桌面宿主机下载校验目标平台 CLI 包，返回 `(archive_path, mirror_label, archive_kind)`。
pub async fn download_cli_asset_with_policy(
    repo: &str,
    platform: &RemotePlatform,
    accel: &DownloadAccelerationOptions,
    cache_dir: &Path,
    pin_policy: CliPinPolicy,
) -> Result<(PathBuf, String, CliArchiveKind), String> {
    let client = build_download_client()?;
    let (asset, tag_opt, expected_sha) =
        resolve_remote_cli_asset_with_policy(&client, repo, platform, accel, pin_policy).await?;
    let kind = if asset.ends_with(".dmg") {
        CliArchiveKind::Dmg
    } else if asset.ends_with(".zip") {
        CliArchiveKind::Zip
    } else {
        CliArchiveKind::TarGz
    };
    let dest_file = cache_dir.join(&asset);

    if let Some(exp) = expected_sha.as_deref()
        && dest_file.is_file()
        && sha256_file(&dest_file).is_ok_and(|got| got.eq_ignore_ascii_case(exp))
    {
        return Ok((dest_file, "本地缓存（已校验 SHA-256）".to_string(), kind));
    }

    let gh_url = match tag_opt.as_deref() {
        Some(tag) => github_release_asset_url(repo, tag, &asset),
        None => github_latest_asset_url(repo, &asset),
    };
    let cands = resolve_github_candidates_with_mode(&gh_url, &asset, None, accel);
    let (used_mirror, _) = download_verified_file(
        &client,
        &cands,
        &dest_file,
        expected_sha.as_deref(),
        None,
        100,
        None,
    )
    .await?;
    Ok((dest_file, used_mirror, kind))
}

/// 探测远端主机 OS 与 CPU 架构（先尝试 POSIX `uname`，若失败回退 Windows PowerShell 探测）。
pub async fn probe_remote_platform_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<RemotePlatform, String> {
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) =
        prepare_ssh_command_with_opts(host, "uname -s; uname -m", password, opts)?;
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .map_err(|_| "探测远端平台架构超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    drop(guard);
    if out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Ok(plat) = parse_remote_platform(&stdout) {
            return Ok(plat);
        }
    }
    if let Ok(win_plat) = probe_windows_remote_platform(host, password, kh).await {
        return Ok(win_plat);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "探测远端平台失败(退出码 {:?}): {}",
        out.status.code(),
        stderr.trim()
    ))
}

/// 通过 SSH `stdin` 将桌面端已下载并校验的归档流式写入远端解压安装。
async fn stream_archive_install_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
    archive_path: &Path,
    kind: CliArchiveKind,
) -> Result<String, String> {
    if kind == CliArchiveKind::Zip {
        return stream_windows_zip_over_ssh(host, password, kh, archive_path).await;
    }
    let remote_script = if kind == CliArchiveKind::Dmg {
        r#"set -eu
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-relay.XXXXXX")
cleanup() {
  if [ -d "$TMP/mnt" ]; then hdiutil detach "$TMP/mnt" -force -quiet >/dev/null 2>&1 || true; fi
  rm -rf "$TMP"
}
trap cleanup EXIT
cat > "$TMP/pkg.dmg"
mkdir -p "$TMP/mnt"
hdiutil attach -nobrowse -readonly -mountpoint "$TMP/mnt" "$TMP/pkg.dmg" >/dev/null
SRC_BIN="$TMP/mnt/zhuye"
[ -f "$SRC_BIN" ] || SRC_BIN=$(find "$TMP/mnt" -maxdepth 2 -type f -name zhuye | head -n 1)
[ -n "$SRC_BIN" ] || { echo "zhuye-relay: binary missing inside dmg" >&2; exit 1; }
mkdir -p "$HOME/.local/bin"
install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
"$HOME/.local/bin/zhuye" --version
"#
    } else {
        r#"set -eu
TMP=$(mktemp -d "${TMPDIR:-/tmp}/zhuye-relay.XXXXXX")
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/pkg.tar.gz"
tar -tzf "$TMP/pkg.tar.gz" >/dev/null 2>&1
tar xzf "$TMP/pkg.tar.gz" -C "$TMP"
SRC_BIN=$(find "$TMP" -maxdepth 3 -type f -name zhuye | head -n 1)
[ -n "$SRC_BIN" ] || { echo "zhuye-relay: binary missing inside archive" >&2; exit 1; }
mkdir -p "$HOME/.local/bin"
install -m 0755 "$SRC_BIN" "$HOME/.local/bin/zhuye"
"$HOME/.local/bin/zhuye" --version
"#
    };

    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, remote_script, password, opts)?;
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "ssh 子进程无 stdin".to_string())?;
        let mut file = tokio::fs::File::open(archive_path)
            .await
            .map_err(|e| format!("打开本地缓存安装包失败: {e}"))?;
        tokio::io::copy(&mut file, &mut stdin)
            .await
            .map_err(|e| format!("经 SSH 推送安装包失败: {e}"))?;
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
        .await
        .map_err(|_| "经 SSH 推送安装 zhuye 超时".to_string())?
        .map_err(|e| format!("等待远端解压安装失败: {e}"))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "SSH 推送安装失败(退出码 {:?}): {}",
            out.status.code(),
            stderr.lines().last().unwrap_or("")
        ));
    }
    let version = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string();
    Ok(version)
}

/// 桌面端中继兜底：本机经 `gh-proxy.com`（遵循 `accel`）下载匹配平台包并经 SSH `stdin` 安装到远端。
pub async fn install_via_desktop_relay_with_accel(
    host: &RemoteHost,
    password: Option<&str>,
    accel: &DownloadAccelerationOptions,
) -> Result<String, String> {
    let kh = ensure_host_trusted_for_cli(host).await?;
    let platform = probe_remote_platform_over_ssh(host, password, kh.clone()).await?;
    let cache_dir = zhuye_config::paths::data_path_or_relative(&["cache", "remote-cli"]);
    let (archive_path, used_mirror, kind) = download_cli_asset_with_policy(
        UPSTREAM_CLI_REPO,
        &platform,
        accel,
        &cache_dir,
        CliPinPolicy::SubmodulePinned,
    )
    .await?;
    let (effective_path, effective_kind) = if kind == CliArchiveKind::Dmg {
        match maybe_repack_darwin_dmg_to_targz(&archive_path, &cache_dir, &platform) {
            Some(repacked) => (repacked, CliArchiveKind::TarGz),
            None => (archive_path, kind),
        }
    } else {
        (archive_path, kind)
    };
    tracing::info!(
        target: "zhuye_remote",
        mirror = %used_mirror,
        triple = %platform.triple,
        "桌面端已完成远端 CLI 包下载，准备经 SSH 推送安装"
    );
    stream_archive_install_over_ssh(host, password, kh, &effective_path, effective_kind).await
}

#[cfg(test)]
#[path = "bootstrap_relay_tests.rs"]
mod tests;
