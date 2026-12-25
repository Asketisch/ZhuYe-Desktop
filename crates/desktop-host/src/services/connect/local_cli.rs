//! 本机 `zhuye` CLI（锁定上游 submodule 版本）下载、安装与本地运行服务。
//!
//! 经全局 `DownloadAccelerationOptions`（默认 `gh-proxy.com` 优先）拉取与当前
//! OS/架构匹配的上游 `zhuye-agent` 预编译二进制，安全校验后落盘到
//! `$ZHUYE_HOME/bin/zhuye[.exe]`（同时可选探测 `~/.local/bin` / `$PATH`），
//! 供用户在桌面本机直接执行或启动 `zhuye serve`。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::domain::download_mirrors::DownloadAccelerationOptions;
use crate::domain::submodule_cli::{
    CliPinPolicy, CliTargetPlatform, UPSTREAM_CLI_REPO, is_cli_version_compatible,
    parse_cli_version_output, upstream_submodule_version,
};
use crate::domain::submodule_cli_archive::{
    download_cli_asset_with_policy, extract_cli_binary_to, find_cached_submodule_archive,
};
use crate::error::{HostError, HostResult};

/// 本机 submodule CLI 二进制安装与版本状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCliStatus {
    pub installed: bool,
    pub binary_path: Option<String>,
    pub installed_version: Option<String>,
    pub submodule_version: String,
    pub matches_submodule: bool,
    pub platform_triple: Option<String>,
    pub archive_cached: bool,
    pub used_mirror: Option<String>,
    pub message: Option<String>,
}

/// 本机运行 `zhuye` CLI 子命令的返回结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCliRunResult {
    pub binary_path: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// 返回本机受管 `zhuye` 二进制安装路径（`$ZHUYE_HOME/bin/zhuye[.exe]`）。
pub fn managed_local_cli_path() -> Option<PathBuf> {
    let name = if cfg!(target_os = "windows") {
        "zhuye.exe"
    } else {
        "zhuye"
    };
    zhuye_config::paths::data_path(&["bin", name])
}

/// 查找本机可用的 `zhuye` 可执行文件：优先 `$ZHUYE_HOME/bin`，其次 `$HOME/.local/bin` 与 `$PATH`。
pub fn find_local_cli_binary() -> Option<PathBuf> {
    if let Some(managed) = managed_local_cli_path()
        && managed.is_file()
    {
        return Some(managed);
    }
    let name = if cfg!(target_os = "windows") {
        "zhuye.exe"
    } else {
        "zhuye"
    };
    if let Some(home) = dirs::home_dir() {
        let local_bin = home.join(".local").join("bin").join(name);
        if local_bin.is_file() {
            return Some(local_bin);
        }
    }
    let path_str = crate::shell_env::effective_path();
    let dirs_iter: Vec<PathBuf> = match path_str {
        Some(ref s) => std::env::split_paths(s.as_str()).collect(),
        None => std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default(),
    };
    for dir in dirs_iter {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

async fn probe_binary_version(bin: &Path) -> Option<String> {
    let mut cmd = tokio::process::Command::new(bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_cli_version_output(&String::from_utf8_lossy(&out.stdout))
}

/// 探测本机 `zhuye` CLI 安装与 submodule 版本对齐状态。
pub async fn local_cli_status() -> LocalCliStatus {
    let submodule_version = upstream_submodule_version().to_string();
    let plat = CliTargetPlatform::current_host();
    let cache_dir = zhuye_config::paths::data_path_or_relative(&["cache", "remote-cli"]);
    let archive_cached = plat
        .as_ref()
        .is_some_and(|p| find_cached_submodule_archive(&cache_dir, p).is_some());

    let Some(bin) = find_local_cli_binary() else {
        return LocalCliStatus {
            installed: false,
            binary_path: None,
            installed_version: None,
            submodule_version,
            matches_submodule: false,
            platform_triple: plat.map(|p| p.triple),
            archive_cached,
            used_mirror: None,
            message: Some("本机尚未安装 zhuye CLI，可通过 gh-proxy 一键下载安装".to_string()),
        };
    };

    let installed_version = probe_binary_version(&bin).await;
    let matches_submodule = installed_version
        .as_deref()
        .is_some_and(|v| is_cli_version_compatible(v, &submodule_version));

    LocalCliStatus {
        installed: true,
        binary_path: Some(bin.display().to_string()),
        installed_version,
        submodule_version,
        matches_submodule,
        platform_triple: plat.map(|p| p.triple),
        archive_cached,
        used_mirror: None,
        message: None,
    }
}

/// 通过 `gh-proxy` 下载并安装/更新与本机系统及 submodule 匹配的 `zhuye` CLI 至 `$ZHUYE_HOME/bin/`。
pub async fn install_local_cli_with_options(
    pin_policy: CliPinPolicy,
    accel: &DownloadAccelerationOptions,
    dest_override: Option<&Path>,
) -> HostResult<LocalCliStatus> {
    let plat = CliTargetPlatform::current_host().ok_or_else(|| HostError {
        msg: "当前系统架构暂不支持上游预编译 CLI 二进制".to_string(),
    })?;
    let dest = dest_override
        .map(Path::to_path_buf)
        .or_else(managed_local_cli_path)
        .ok_or_else(|| HostError {
            msg: "无法定位数据目录以安装本机 zhuye CLI".to_string(),
        })?;
    let cache_dir = zhuye_config::paths::data_path_or_relative(&["cache", "remote-cli"]);
    let (archive_path, used_mirror, kind) =
        download_cli_asset_with_policy(UPSTREAM_CLI_REPO, &plat, accel, &cache_dir, pin_policy)
            .await
            .map_err(HostError::from)?;

    let dest_clone = dest.clone();
    let is_win = plat.is_windows;
    tokio::task::spawn_blocking(move || {
        extract_cli_binary_to(&archive_path, kind, is_win, &dest_clone)
    })
    .await
    .map_err(|e| HostError {
        msg: format!("解压任务中断: {e}"),
    })?
    .map_err(HostError::from)?;

    let installed_version = probe_binary_version(&dest).await;
    let submodule_version = upstream_submodule_version().to_string();
    let matches_submodule = installed_version
        .as_deref()
        .is_some_and(|v| is_cli_version_compatible(v, &submodule_version));

    Ok(LocalCliStatus {
        installed: true,
        binary_path: Some(dest.display().to_string()),
        installed_version,
        submodule_version,
        matches_submodule,
        platform_triple: Some(plat.triple),
        archive_cached: true,
        used_mirror: Some(used_mirror),
        message: Some("本机 zhuye CLI 已安装就绪".to_string()),
    })
}

/// 使用全局下载加速配置一键下载安装/升级本机 `zhuye` CLI。
pub async fn install_local_cli(pin_policy: Option<CliPinPolicy>) -> HostResult<LocalCliStatus> {
    let accel = crate::services::download::global_accel_options();
    install_local_cli_with_options(pin_policy.unwrap_or_default(), &accel, None).await
}

/// 在本机运行受管（或 `$PATH`）`zhuye` CLI 命令并返回标准输出（限短时诊断/单轮执行）。
pub async fn run_local_cli_command(
    args: &[String],
    cwd: Option<&Path>,
) -> HostResult<LocalCliRunResult> {
    let bin = find_local_cli_binary().ok_or_else(|| HostError {
        msg: "本机未检测到 zhuye CLI，请先点击下载安装".to_string(),
    })?;
    let mut cmd = tokio::process::Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| HostError {
            msg: "本机 zhuye CLI 执行超时".to_string(),
        })?
        .map_err(|e| HostError {
            msg: format!("启动本机 zhuye CLI 失败: {e}"),
        })?;
    Ok(LocalCliRunResult {
        binary_path: bin.display().to_string(),
        exit_code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::download_mirrors::MirrorMode;
    use sha2::{Digest, Sha256};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn install_local_cli_via_gh_proxy_and_run_version() {
        let _ = crate::state::MinimalAgent::ensure_isolated_zhuye_home_for_test();
        let plat = CliTargetPlatform::current_host().expect("当前宿主机应受支持");
        if plat.is_darwin {
            // macOS 上真实 DMG 依赖 hdiutil，单元测试走 .tar.gz 通用提取在 cli_archive 已验证，
            // 这里跳过真实 dmg 构造，改在 Linux/Windows 验证完整下载→解压→执行闭环。
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let ver = upstream_submodule_version();
        let asset = plat.default_asset_name(ver);
        let bin_payload = if plat.is_windows {
            b"stub-exe".to_vec()
        } else {
            format!("#!/bin/sh\necho 'zhuye {ver}'\n").into_bytes()
        };
        let pkg_dir = work.path().join(format!("zhuye-{ver}-{}", plat.triple));
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join(plat.binary_filename()), &bin_payload).unwrap();

        let archive = work.path().join(&asset);
        let status = std::process::Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(work.path())
            .arg(format!("zhuye-{ver}-{}", plat.triple))
            .status()
            .unwrap();
        assert!(status.success());

        let bytes = std::fs::read(&archive).unwrap();
        let sha: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/SHA256SUMS.txt"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sha}  {asset}\n")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/{asset}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&server)
            .await;

        let dest = work.path().join("install").join(plat.binary_filename());
        let accel = DownloadAccelerationOptions {
            mode: MirrorMode::CustomOnly,
            custom_mirror: Some(server.uri()),
        };
        let st = install_local_cli_with_options(CliPinPolicy::SubmodulePinned, &accel, Some(&dest))
            .await
            .expect("local cli install should pass");
        assert!(st.installed);
        assert_eq!(
            st.binary_path.as_deref(),
            Some(dest.to_string_lossy().as_ref())
        );
        if !plat.is_windows {
            assert!(st.matches_submodule);
            assert_eq!(st.installed_version.as_deref(), Some(ver));
        }
    }
}
