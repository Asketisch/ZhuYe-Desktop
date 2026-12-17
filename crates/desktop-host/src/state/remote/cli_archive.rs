//! 上游 `zhuye` CLI 归档的安全校验、本机解包、macOS DMG 预打包及缓存命中探测。

use std::path::{Path, PathBuf};

use crate::domain::submodule_cli::{CliArchiveKind, CliTargetPlatform, upstream_submodule_version};
use crate::services::download::{
    extract_tar_archive_safely, extract_zip_archive_safely, sha256_file,
};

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
    if let Some(parent) = dest_bin.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;
    }
    let stage = dest_bin.with_extension("tmp");
    std::fs::copy(&src, &stage).map_err(|e| format!("复制可执行文件失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stage, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("设置执行权限失败: {e}"))?;
    }
    std::fs::rename(&stage, dest_bin).map_err(|e| format!("写入可执行文件失败: {e}"))?;
    Ok(())
}

/// 若当前桌面端运行在 macOS 且目标也是 macOS，把 `.dmg` 预先解包重打包为标准 `.tar.gz`，
/// 避免远端 SSH 无头会话调用 `hdiutil attach` 因权限/GUI 上下文失败。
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
    let stage_tar = cache_dir.join(format!("{stem}.relay.tar.gz.tmp"));
    let file = std::fs::File::create(&stage_tar).ok()?;
    let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(enc);
    builder
        .append_path_with_name(&bin_dest, format!("{stem}/zhuye"))
        .ok()?;
    let enc = builder.into_inner().ok()?;
    enc.finish().ok()?;
    std::fs::rename(&stage_tar, &repack_path).ok()?;
    Some(repack_path)
}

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

/// 在 `$ZHUYE_HOME/cache/remote-cli` 中探测是否存在匹配当前 submodule 版本与目标平台的完整已缓存归档。
pub fn find_cached_submodule_archive(
    cache_dir: &Path,
    platform: &CliTargetPlatform,
) -> Option<(PathBuf, CliArchiveKind)> {
    let ver = upstream_submodule_version();
    let default_name = platform.default_asset_name(ver);
    let candidate = cache_dir.join(&default_name);
    if candidate.is_file() && sha256_file(&candidate).is_ok() {
        let kind = if default_name.ends_with(".dmg") {
            CliArchiveKind::Dmg
        } else if default_name.ends_with(".zip") {
            CliArchiveKind::Zip
        } else {
            CliArchiveKind::TarGz
        };
        return Some((candidate, kind));
    }
    None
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
