//! CEF 归档防 zip-slip/软链逃逸校验解压与 `current` 原子目录链接切换。

use std::path::Path;

pub(crate) use crate::services::download::extract_tar_archive_safely as extract_archive_safely;
#[cfg(test)]
pub(crate) use crate::services::download::{has_unsafe_path_component, is_safe_symlink_target};

/// 原子切换 `current` 软链（Windows 下回退 Junction / 重命名）。
pub(crate) fn switch_current_link(target: &Path, current: &Path) -> Result<(), String> {
    if current.exists() || current.symlink_metadata().is_ok() {
        let _ = std::fs::remove_file(current);
        let _ = std::fs::remove_dir_all(current);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, current)
            .map_err(|e| format!("创建 CEF current 软链失败: {e}"))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // std 的 Junction API（`junction_point` / `symlink_junction`）截至 stable
        // 1.100 仍是 unstable 特性（E0658，run 48363746501 Windows 三腿实证）。
        // Junction 无需管理员或开发者模式权限，改走系统 `mklink /J` 创建；
        // 经 `raw_arg` 原样拼接命令行以完全掌控引号。Windows 文件名不可能
        // 含双引号；`%` 即使在引号内也会被 cmd 变量展开，一并拒绝防注入。
        let link = current.to_string_lossy();
        let target_str = target.to_string_lossy();
        if link.contains('%') || target_str.contains('%') {
            return Err("创建 CEF current 目录链接失败: 路径包含 cmd 元字符".into());
        }
        let status = std::process::Command::new("cmd.exe")
            .raw_arg("/C")
            .raw_arg(format!("mklink /J \"{link}\" \"{target_str}\""))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match status {
            Ok(s) if s.success() => Ok(()),
            _ => std::fs::rename(target, current)
                .map_err(|e| format!("创建 CEF current 目录链接失败: {e}")),
        }
    }
}
