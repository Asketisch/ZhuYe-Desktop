//! 上游 `zhuye` CLI 归档的镜像下载、SHA-256 校验、本机解包、macOS DMG 预打包及缓存探测。
//!
//! 同时服务本机 CLI 安装（`services::connect::local_cli`）与 `remote-connect`
//! 扩展中继请求的跨平台 CLI 包准备（`remote_ext::reverse_rpc`）。

use std::path::{Path, PathBuf};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, github_latest_asset_url, github_release_asset_url,
    resolve_github_api_candidates_with_mode, resolve_github_candidates_with_mode,
};
use crate::domain::submodule_cli::{
    CliArchiveKind, CliPinPolicy, CliTargetPlatform, UPSTREAM_CLI_REPO, select_cli_asset_from_sums,
    upstream_submodule_tag, upstream_submodule_version,
};
use crate::services::download::{
    build_download_client, download_verified_file, extract_tar_archive_safely,
    extract_zip_archive_safely, fetch_text_with_failover, sha256_file,
};
use crate::services::plugins::release_catalog::parse_sha256sums;

const SHA256SUMS_FILE: &str = "SHA256SUMS.txt";
const SHA256SUMS_MAX_BYTES: usize = 512 * 1024;
const API_MAX_BYTES: usize = 512 * 1024;

/// 定位归档解包目录中的 `zhuye` / `zhuye.exe` 可执行文件。
pub fn find_cli_binary_in_dir(dir: &Path, is_windows: bool) -> Option<PathBuf> {
    let target_name = if is_windows { "zhuye.exe" } else { "zhuye" };
    let direct = dir.join(target_name);
    if direct.is_file() {
        return Some(direct);
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && entry.file_name() == target_name {
            return Some(p);
        }
        if p.is_dir() {
            subdirs.push(p);
        }
    }
    for sub in subdirs {
        let cand = sub.join(target_name);
        if cand.is_file() {
            return Some(cand);
        }
        if let Ok(inner) = std::fs::read_dir(&sub) {
            for e in inner.flatten() {
                let p = e.path();
                if p.is_dir() {
                    let deep = p.join(target_name);
                    if deep.is_file() {
                        return Some(deep);
                    }
                }
            }
        }
    }
    None
}

/// 在本机从 `.tar.gz` / `.zip` / `.dmg` 安全提取 `zhuye` 可执行文件至 `dest_bin`。
pub fn extract_cli_binary_to(
    archive_path: &Path,
    kind: CliArchiveKind,
    is_windows: bool,
    dest_bin: &Path,
) -> Result<(), String> {
    let tmp = tempfile::Builder::new()
        .prefix("zhuye-cli-extract-")
        .tempdir()
        .map_err(|e| format!("创建临时解压目录失败: {e}"))?;
    match kind {
        CliArchiveKind::TarGz => {
            extract_tar_archive_safely(archive_path, tmp.path())?;
        }
        CliArchiveKind::Zip => {
            extract_zip_archive_safely(archive_path, tmp.path())?;
        }
        CliArchiveKind::Dmg => {
            extract_from_macos_dmg(archive_path, tmp.path())?;
        }
    }
    let src = find_cli_binary_in_dir(tmp.path(), is_windows).ok_or_else(|| {
        format!(
            "安装包 {} 内未找到 {} 可执行文件",
            archive_path.display(),
            if is_windows { "zhuye.exe" } else { "zhuye" }
        )
    })?;
    let parent = dest_bin
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;
    let stage = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("创建临时可执行文件失败: {e}"))?;
    std::fs::copy(&src, stage.path()).map_err(|e| format!("复制可执行文件失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(stage.path(), std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("设置执行权限失败: {e}"))?;
    }
    stage
        .persist(dest_bin)
        .map_err(|e| format!("写入可执行文件失败: {}", e.error))?;
    Ok(())
}

/// 若当前桌面端与目标均为 macOS，把 `.dmg` 预先重打包为标准 `.tar.gz`，避免远端无头会话 `hdiutil` 失败。
#[cfg(target_os = "macos")]
pub fn maybe_repack_darwin_dmg_to_targz(
    dmg_path: &Path,
    cache_dir: &Path,
    platform: &CliTargetPlatform,
) -> Option<PathBuf> {
    if !platform.is_darwin {
        return None;
    }
    let stem = dmg_path.file_stem()?.to_string_lossy();
    let repack_path = cache_dir.join(format!("{stem}.relay.tar.gz"));
    if repack_path.is_file() {
        return Some(repack_path);
    }
    let tmp = tempfile::Builder::new()
        .prefix("zhuye-dmg-repack-")
        .tempdir()
        .ok()?;
    let bin_dest = tmp.path().join(&*stem).join("zhuye");
    extract_cli_binary_to(dmg_path, CliArchiveKind::Dmg, false, &bin_dest).ok()?;
    let stage_tar = tempfile::NamedTempFile::new_in(cache_dir).ok()?;
    let file = stage_tar.reopen().ok()?;
    let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(enc);
    builder
        .append_path_with_name(&bin_dest, format!("{stem}/zhuye"))
        .ok()?;
    let enc = builder.into_inner().ok()?;
    enc.finish().ok()?;
    stage_tar.persist(&repack_path).ok()?;
    Some(repack_path)
}

/// 非 macOS 平台不支持本机 `.dmg` 重打包，恒返回 `None` 并回退到上游发布的 `.tar.gz` 归档。
#[cfg(not(target_os = "macos"))]
pub fn maybe_repack_darwin_dmg_to_targz(
    _dmg_path: &Path,
    _cache_dir: &Path,
    _platform: &CliTargetPlatform,
) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "macos")]
fn extract_from_macos_dmg(dmg_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let mnt = dest_dir.join("mnt");
    std::fs::create_dir_all(&mnt).map_err(|e| format!("创建 DMG 挂载目录失败: {e}"))?;
    let mut cmd = std::process::Command::new("hdiutil");
    cmd.args(["attach", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mnt)
        .arg(dmg_path);
    let out = cmd
        .output()
        .map_err(|e| format!("执行 hdiutil 挂载失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "hdiutil 挂载 DMG 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let copy_res = find_cli_binary_in_dir(&mnt, false).map_or_else(
        || Err("DMG 镜像内未找到 zhuye 二进制".to_string()),
        |src| {
            // 修复原因/依据：拒绝复制 DMG 内的符号链接，防止挂载映像借软链接窃取宿主机文件。
            if !std::fs::symlink_metadata(&src).is_ok_and(|m| m.file_type().is_file()) {
                return Err("DMG 镜像内 zhuye 目标不是常规文件（已拒绝符号链接）".to_string());
            }
            std::fs::copy(&src, dest_dir.join("zhuye"))
                .map(|_| ())
                .map_err(|e| format!("从 DMG 提取 zhuye 失败: {e}"))
        },
    );
    let _ = std::process::Command::new("hdiutil")
        .args(["detach"])
        .arg(&mnt)
        .args(["-force", "-quiet"])
        .status();
    copy_res
}

#[cfg(not(target_os = "macos"))]
fn extract_from_macos_dmg(_dmg_path: &Path, _dest_dir: &Path) -> Result<(), String> {
    Err("仅 macOS 宿主支持本机挂载 .dmg 提取二进制".to_string())
}

fn is_safe_asset_filename(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains("..")
        && !name.contains(['/', '\\', '?', '#', '\0'])
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn read_cached_expected_sha(cache_dir: &Path, asset_name: &str) -> Option<String> {
    let sidecar = cache_dir.join(format!("{asset_name}.sha256"));
    if let Ok(text) = std::fs::read_to_string(&sidecar)
        && let Some(hex) = parse_sha256sums(&text).get(asset_name).cloned()
    {
        return Some(hex);
    }
    let sums_path = cache_dir.join(SHA256SUMS_FILE);
    std::fs::read_to_string(&sums_path)
        .ok()
        .and_then(|t| parse_sha256sums(&t).get(asset_name).cloned())
}

/// 在 `$ZHUYE_HOME/cache/remote-cli` 中探测是否存在匹配当前 submodule 版本与目标平台的已校验缓存归档。
pub fn find_cached_submodule_archive(
    cache_dir: &Path,
    platform: &CliTargetPlatform,
) -> Option<(PathBuf, CliArchiveKind)> {
    let ver = upstream_submodule_version();
    let default_name = platform.default_asset_name(ver);
    if !is_safe_asset_filename(&default_name) {
        return None;
    }
    let candidate = cache_dir.join(&default_name);
    if !std::fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_file()) {
        return None;
    }
    // 修复原因/依据：必须与本地缓存的预期 SHA-256 摘要比对，避免仅判断文件可读即放行被篡改缓存。
    let expected = read_cached_expected_sha(cache_dir, &default_name)?;
    let actual = sha256_file(&candidate).ok()?;
    if !actual.eq_ignore_ascii_case(&expected) {
        return None;
    }
    let kind = if default_name.ends_with(".dmg") {
        CliArchiveKind::Dmg
    } else if default_name.ends_with(".zip") {
        CliArchiveKind::Zip
    } else {
        CliArchiveKind::TarGz
    };
    Some((candidate, kind))
}

fn parse_cli_asset_from_sums(
    sums_text: &str,
    platform: &CliTargetPlatform,
) -> Option<(String, String)> {
    let parsed = parse_sha256sums(sums_text);
    select_cli_asset_from_sums(
        parsed.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        platform,
    )
    .map(|(name, sha, _)| (name, sha))
}

async fn resolve_cli_asset_with_policy(
    client: &reqwest::Client,
    repo: &str,
    platform: &CliTargetPlatform,
    accel: &DownloadAccelerationOptions,
    pin_policy: CliPinPolicy,
) -> Result<(String, Option<String>, String), String> {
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
            && let Some((asset, sha)) = parse_cli_asset_from_sums(&text, platform)
        {
            return Ok((asset, Some(pinned_tag.to_string()), sha));
        }
        if pin_policy == CliPinPolicy::SubmoduleStrict {
            return Err(format!(
                "未能获取上游 {repo} ({pinned_tag}) 的 {SHA256SUMS_FILE} 校验和，已拒绝无校验下载"
            ));
        }
    }

    let sums_url = github_latest_asset_url(repo, SHA256SUMS_FILE);
    let sums_cands = resolve_github_candidates_with_mode(&sums_url, SHA256SUMS_FILE, None, accel);
    if let Ok((text, _)) = fetch_text_with_failover(client, &sums_cands, SHA256SUMS_MAX_BYTES).await
        && let Some((asset, sha)) = parse_cli_asset_from_sums(&text, platform)
    {
        return Ok((asset, None, sha));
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
    let tag_sums_url = github_release_asset_url(repo, &tag, SHA256SUMS_FILE);
    let tag_cands =
        resolve_github_candidates_with_mode(&tag_sums_url, SHA256SUMS_FILE, None, accel);
    let (text, _) = fetch_text_with_failover(client, &tag_cands, SHA256SUMS_MAX_BYTES)
        .await
        .map_err(|e| {
            format!("拉取上游 {repo} ({tag}) 的 {SHA256SUMS_FILE} 失败（拒绝无校验下载）: {e}")
        })?;
    let (asset, sha) = parse_cli_asset_from_sums(&text, platform).ok_or_else(|| {
        format!("上游 {repo} ({tag}) 的 {SHA256SUMS_FILE} 未包含匹配当前平台的 CLI 校验和")
    })?;
    Ok((asset, Some(tag), sha))
}

/// 按版本策略在桌面宿主机经 `gh-proxy` 下载并校验目标平台 CLI 包，返回 `(archive_path, mirror_label, kind)`。
pub async fn download_cli_asset_with_policy(
    repo: &str,
    platform: &CliTargetPlatform,
    accel: &DownloadAccelerationOptions,
    cache_dir: &Path,
    pin_policy: CliPinPolicy,
) -> Result<(PathBuf, String, CliArchiveKind), String> {
    let client = build_download_client()?;
    let (asset, tag_opt, expected_sha) =
        resolve_cli_asset_with_policy(&client, repo, platform, accel, pin_policy).await?;
    if !is_safe_asset_filename(&asset) {
        return Err(format!("非法的上游 CLI 归档文件名: {asset:?}"));
    }
    let kind = if asset.ends_with(".dmg") {
        CliArchiveKind::Dmg
    } else if asset.ends_with(".zip") {
        CliArchiveKind::Zip
    } else {
        CliArchiveKind::TarGz
    };
    let dest_file = cache_dir.join(&asset);

    if dest_file.is_file()
        && sha256_file(&dest_file).is_ok_and(|got| got.eq_ignore_ascii_case(&expected_sha))
    {
        return Ok((dest_file, "本地缓存（已校验 SHA-256）".to_string(), kind));
    }

    let gh_url = match tag_opt.as_deref() {
        Some(tag) => github_release_asset_url(repo, tag, &asset),
        None => github_latest_asset_url(repo, &asset),
    };
    let cands = resolve_github_candidates_with_mode(&gh_url, &asset, None, accel);
    let (used_mirror, actual_sha) = download_verified_file(
        &client,
        &cands,
        &dest_file,
        Some(&expected_sha),
        None,
        100,
        None,
    )
    .await?;
    let _ = std::fs::write(
        cache_dir.join(format!("{asset}.sha256")),
        format!("{actual_sha}  {asset}\n"),
    );
    Ok((dest_file, used_mirror, kind))
}

/// 为当前宿主机直接下载（若需）或复用缓存，顺带返回 `UPSTREAM_CLI_REPO` 标识。
pub async fn download_relay_cli_for_platform(
    platform: &CliTargetPlatform,
    accel: &DownloadAccelerationOptions,
    cache_dir: &Path,
) -> Result<(PathBuf, String, CliArchiveKind), String> {
    let (archive_path, used_mirror, kind) = download_cli_asset_with_policy(
        UPSTREAM_CLI_REPO,
        platform,
        accel,
        cache_dir,
        CliPinPolicy::SubmodulePinned,
    )
    .await?;
    if kind == CliArchiveKind::Dmg
        && let Some(repacked) = maybe_repack_darwin_dmg_to_targz(&archive_path, cache_dir, platform)
    {
        return Ok((repacked, used_mirror, CliArchiveKind::TarGz));
    }
    Ok((archive_path, used_mirror, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_targz_and_locate_zhuye_binary() {
        let tmp = tempfile::tempdir().unwrap();
        let pkg_dir = tmp.path().join("zhuye-0.1.27-x86_64-unknown-linux-gnu");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join("zhuye"), b"#!/bin/sh\necho ok\n").unwrap();

        let tgz = tmp.path().join("pkg.tar.gz");
        let f = std::fs::File::create(&tgz).unwrap();
        let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
        let mut tar_b = tar::Builder::new(enc);
        tar_b
            .append_dir_all("zhuye-0.1.27-x86_64-unknown-linux-gnu", &pkg_dir)
            .unwrap();
        tar_b.into_inner().unwrap().finish().unwrap();

        let out_bin = tmp.path().join("bin").join("zhuye");
        extract_cli_binary_to(&tgz, CliArchiveKind::TarGz, false, &out_bin).unwrap();
        assert_eq!(std::fs::read(&out_bin).unwrap(), b"#!/bin/sh\necho ok\n");
    }
}
