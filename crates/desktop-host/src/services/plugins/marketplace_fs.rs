//! 插件市场文件与注册表持久化辅助函数（自 `marketplace_ops.rs` 拆分以维持 ≤500 行预算）。

use std::path::Path;

use zhuye_plugin::KnownMarketplacesFile;

use crate::error::{HostError, HostResult};

pub(super) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("创建目录 {} 失败: {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("读目录 {} 失败: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("遍历目录失败: {e}"))?;
        let ty = entry
            .file_type()
            .map_err(|e| format!("读文件类型失败: {e}"))?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("复制文件 {} 失败: {e}", target.display()))?;
        }
    }
    Ok(())
}

pub(crate) fn load_known_marketplaces_file(path: &Path) -> HostResult<KnownMarketplacesFile> {
    if !path.exists() {
        return Ok(KnownMarketplacesFile::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| HostError {
        msg: format!("read marketplaces.json failed: {e}"),
    })?;
    serde_json::from_str(&text).map_err(|e| HostError {
        msg: format!("parse marketplaces.json failed: {e}"),
    })
}

pub(super) fn write_known_marketplaces_file(
    path: &Path,
    file: &KnownMarketplacesFile,
) -> HostResult<()> {
    let json = serde_json::to_string_pretty(file).map_err(|e| HostError {
        msg: format!("serialize marketplaces.json failed: {e}"),
    })?;
    crate::persistence::write_atomic(path, json.as_bytes()).map_err(|e| HostError {
        msg: format!("write marketplaces.json failed: {e}"),
    })
}

pub(super) fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

pub(super) fn exe_file_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub(super) fn copy_executable(src: &Path, dst: &Path) -> HostResult<()> {
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| HostError {
        msg: format!("创建目录失败: {e}"),
    })?;
    let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| HostError {
        msg: format!("创建临时二进制失败: {e}"),
    })?;
    std::fs::copy(src, tmp.path()).map_err(|e| HostError {
        msg: format!("复制二进制 {} 失败: {e}", src.display()),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o755));
    }
    tmp.persist(dst).map_err(|e| HostError {
        msg: format!("落盘二进制 {} 失败: {}", dst.display(), e.error),
    })?;
    Ok(())
}
