//! 远端 `zhuye` 安装桌面端 `gh-proxy.com` 中继兜底与建连阶段辅助工具。
//!
//! 当远端主机处于受限内网无法直连 `gh-proxy.com` / GitHub，或缺少 `curl`/`wget` 时，
//! 由桌面宿主机经 `gh-proxy.com`（遵循 `global_accel_options()`）下载并校验 SHA-256，
//! 再通过 SSH `stdin` 管道流式推送至远端解压并安装到 `$HOME/.local/bin/zhuye`。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_api_candidates_with_mode, resolve_github_candidates_with_mode,
};
use crate::services::download::{
    build_download_client, download_verified_file, fetch_text_with_failover, sha256_file,
};
use crate::services::plugins::release_catalog::parse_sha256sums;

use super::RemoteHost;
use super::bootstrap::exit_message;
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{SshCommandOpts, prepare_ssh_command_with_opts, spawn_error_message};

/// 上游 ZhuYe CLI GitHub 仓库。
pub const UPSTREAM_CLI_REPO: &str = "Asketisch/ZhuYe";
const SHA256SUMS_FILE: &str = "SHA256SUMS.txt";
const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;
const API_MAX_BYTES: usize = 512 * 1024;

/// SSH 远程会话建连阶段状态（供弹窗与控制页实时展示自动安装与配置同步进度）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum RemoteConnectStage {
    /// 正在建立 SSH 连接并准备远端工作区。
    Connecting,
    /// 远端未找到 `zhuye`，正在通过 `gh-proxy.com` 加速下载并安装。
    InstallingCli { relay: bool },
    /// 远端 `zhuye` 安装完成。
    InstalledCli { version: String },
    /// 正在同步本地模型组与加密凭据。
    SyncingConfig,
    /// 正在远端启动 `zhuye serve` 并等待握手。
    StartingServe,
}

/// 归一化后的远端平台与架构描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePlatform {
    pub os: &'static str,
    pub arch: &'static str,
    pub triple: String,
    pub dmg_arch: &'static str,
    pub is_darwin: bool,
}

/// 解析 `uname -s; uname -m` 输出为受支持的目标平台；不支持时返回约定退出码 `4`/`5`。
pub fn parse_remote_platform(stdout: &str) -> Result<RemotePlatform, (Option<i32>, String)> {
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let os_raw = lines.next().unwrap_or("");
    let arch_raw = lines.next().unwrap_or("");
    let arch = match arch_raw {
        "x86_64" | "amd64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        _ => return Err((Some(5), exit_message(Some(5), arch_raw))),
    };
    match os_raw {
        "Linux" => Ok(RemotePlatform {
            os: "Linux",
            arch,
            triple: format!("{arch}-unknown-linux-gnu"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" },
            is_darwin: false,
        }),
        "Darwin" => Ok(RemotePlatform {
            os: "Darwin",
            arch,
            triple: format!("{arch}-apple-darwin"),
            dmg_arch: if arch == "aarch64" { "arm64" } else { "x86_64" },
            is_darwin: true,
        }),
        _ => Err((Some(4), exit_message(Some(4), os_raw))),
    }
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
                || lower.contains("找不到文件")))
        || lower.contains("退出码 some(127)")
        || lower.contains("exit code 127")
}

/// 从 `SHA256SUMS.txt` 提取匹配远端平台的主 CLI 包文件名与 SHA-256。
pub fn parse_cli_asset_from_sha256sums(
    sums_text: &str,
    platform: &RemotePlatform,
) -> Option<(String, String)> {
    let parsed = parse_sha256sums(sums_text);
    let mut entries: Vec<(String, String)> = parsed
        .into_iter()
        .filter(|(name, _)| name.starts_with("zhuye-") && !name.starts_with("zhuye-plugin-"))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let tar_suffix = format!("-{}.tar.gz", platform.triple);
    if let Some(hit) = entries.iter().find(|(name, _)| name.ends_with(&tar_suffix)) {
        return Some(hit.clone());
    }
    if platform.is_darwin {
        let dmg_suffix = format!("-{}-apple-darwin.dmg", platform.dmg_arch);
        if let Some(hit) = entries.iter().find(|(name, _)| name.ends_with(&dmg_suffix)) {
            return Some(hit.clone());
        }
    }
    None
}

/// 解析待下载的上游 CLI 资产名称、可选 tag 与 SHA-256 校验和（优先经 `gh-proxy.com` 拉取 `SHA256SUMS.txt`）。
pub async fn resolve_remote_cli_asset(
    client: &reqwest::Client,
    repo: &str,
    platform: &RemotePlatform,
    accel: &DownloadAccelerationOptions,
) -> Result<(String, Option<String>, Option<String>), String> {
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
    let ver = tag.trim_start_matches(['v', 'V']);
    let asset = if platform.is_darwin {
        format!("zhuye-{ver}-{}-apple-darwin.dmg", platform.dmg_arch)
    } else {
        format!("zhuye-{ver}-{}.tar.gz", platform.triple)
    };
    Ok((asset, Some(tag), None))
}

/// 在桌面宿主机经 `gh-proxy.com`（遵循 `accel`）下载并校验目标平台 CLI 包，返回本地缓存路径与命中源。
pub async fn download_cli_asset_with_cache(
    repo: &str,
    platform: &RemotePlatform,
    accel: &DownloadAccelerationOptions,
    cache_dir: &Path,
) -> Result<(PathBuf, String, bool), String> {
    let client = build_download_client()?;
    let (asset, tag_opt, expected_sha) =
        resolve_remote_cli_asset(&client, repo, platform, accel).await?;
    let is_dmg = asset.ends_with(".dmg");
    let dest_file = cache_dir.join(&asset);

    if let Some(exp) = expected_sha.as_deref()
        && dest_file.is_file()
        && sha256_file(&dest_file).is_ok_and(|got| got.eq_ignore_ascii_case(exp))
    {
        return Ok((dest_file, "本地缓存（已校验 SHA-256）".to_string(), is_dmg));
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
    Ok((dest_file, used_mirror, is_dmg))
}

/// 探测远端主机 OS 与 CPU 架构（独立于 `curl`/`wget`）。
async fn probe_remote_platform_over_ssh(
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
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "探测远端平台失败(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_remote_platform(&stdout).map_err(|(_, msg)| msg)
}

/// 通过 SSH `stdin` 将桌面端已下载并校验的归档流式写入远端解压安装。
async fn stream_archive_install_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
    archive_path: &Path,
    is_dmg: bool,
) -> Result<String, String> {
    let remote_script = if is_dmg {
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
    let (archive_path, used_mirror, is_dmg) =
        download_cli_asset_with_cache(UPSTREAM_CLI_REPO, &platform, accel, &cache_dir).await?;
    tracing::info!(
        target: "zhuye_remote",
        mirror = %used_mirror,
        triple = %platform.triple,
        "桌面端已完成远端 CLI 包下载，准备经 SSH 推送安装"
    );
    stream_archive_install_over_ssh(host, password, kh, &archive_path, is_dmg).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::download_mirrors::MirrorMode;
    use sha2::{Digest, Sha256};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn not_found_detector_matches_common_posix_shells_only() {
        assert!(is_zhuye_not_found_error(
            "SSH/远端 serve 提前退出: sh: 1: exec: zhuye: not found"
        ));
        assert!(is_zhuye_not_found_error(
            "bash: line 1: zhuye: command not found"
        ));
        assert!(is_zhuye_not_found_error("zsh:1: command not found: zhuye"));
        assert!(is_zhuye_not_found_error(
            "远端同步失败(退出码 Some(127)): sh: 1: exec: zhuye: not found"
        ));
        assert!(!is_zhuye_not_found_error(
            "SSH/远端 serve 提前退出: Permission denied (publickey,password)."
        ));
        assert!(!is_zhuye_not_found_error(
            "远端 serve 报错: missing active model group"
        ));
    }

    #[test]
    fn sha256sums_parser_selects_linux_targz_and_darwin_dmg() {
        let sums = "\
1111111111111111111111111111111111111111111111111111111111111111  zhuye-plugin-kms-0.1.0-aarch64-unknown-linux-gnu.tar.gz
2222222222222222222222222222222222222222222222222222222222222222  zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz
3333333333333333333333333333333333333333333333333333333333333333  zhuye-0.1.27-arm64-apple-darwin.dmg
";
        let linux_arm = parse_remote_platform("Linux\naarch64\n").unwrap();
        let (f1, s1) = parse_cli_asset_from_sha256sums(sums, &linux_arm).unwrap();
        assert_eq!(f1, "zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz");
        assert_eq!(
            s1,
            "2222222222222222222222222222222222222222222222222222222222222222"
        );

        let mac_arm = parse_remote_platform("Darwin\narm64\n").unwrap();
        let (f2, s2) = parse_cli_asset_from_sha256sums(sums, &mac_arm).unwrap();
        assert_eq!(f2, "zhuye-0.1.27-arm64-apple-darwin.dmg");
        assert_eq!(
            s2,
            "3333333333333333333333333333333333333333333333333333333333333333"
        );
    }

    #[tokio::test]
    async fn download_cli_asset_uses_mirror_verifies_sha256_and_hits_cache() {
        let work = tempfile::tempdir().unwrap();
        let pkg_dir = work.path().join("zhuye-0.1.27-aarch64-unknown-linux-gnu");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join("zhuye"), b"stub-zhuye-bin").unwrap();
        let archive = work.path().join("sample.tar.gz");
        let status = std::process::Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(work.path())
            .arg("zhuye-0.1.27-aarch64-unknown-linux-gnu")
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&archive).unwrap();
        let sha: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let asset = "zhuye-0.1.27-aarch64-unknown-linux-gnu.tar.gz";

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/SHA256SUMS.txt"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{asset}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.clone()))
            .mount(&server)
            .await;

        let plat = parse_remote_platform("Linux\naarch64\n").unwrap();
        let cache = work.path().join("cache");
        let accel = DownloadAccelerationOptions {
            mode: MirrorMode::CustomOnly,
            custom_mirror: Some(server.uri()),
        };
        let (path1, _, is_dmg) =
            download_cli_asset_with_cache(UPSTREAM_CLI_REPO, &plat, &accel, &cache)
                .await
                .expect("relay download should pass");
        assert!(!is_dmg);
        assert_eq!(std::fs::read(&path1).unwrap(), bytes);

        // 第二次应直接命中已校验缓存
        let (_path2, mirror2, _) =
            download_cli_asset_with_cache(UPSTREAM_CLI_REPO, &plat, &accel, &cache)
                .await
                .expect("cache hit should pass");
        assert!(mirror2.contains("缓存"));
    }
}
