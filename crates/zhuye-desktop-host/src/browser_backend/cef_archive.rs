//! CEF 归档防 zip-slip/软链逃逸校验解压与 `current` 原子目录链接切换。

use std::path::{Component, Path};

/// 严格校验归档成员路径与软链接目标后再解压，防范 zip-slip 与符号链接越界逃逸。
pub(crate) fn extract_archive_safely(archive: &Path, dest: &Path) -> Result<(), String> {
    let list = std::process::Command::new("tar")
        .arg("-tvf")
        .arg(archive)
        .output()
        .map_err(|e| format!("执行 tar 校验失败: {e}"))?;
    if !list.status.success() {
        return Err(format!(
            "读取归档列表失败: {}",
            String::from_utf8_lossy(&list.stderr)
        ));
    }

    let names = std::process::Command::new("tar")
        .arg("-tf")
        .arg(archive)
        .output()
        .map_err(|e| format!("读取归档文件名失败: {e}"))?;
    if !names.status.success() {
        return Err("读取归档成员清单失败".to_string());
    }
    for entry in String::from_utf8_lossy(&names.stdout).lines() {
        if has_unsafe_path_component(Path::new(entry)) {
            return Err(format!("归档包含非法路径条目（已拦截）: {entry}"));
        }
    }
    for verbose_line in String::from_utf8_lossy(&list.stdout).lines() {
        if let Some((member, target)) = parse_symlink_from_tar_verbose(verbose_line) {
            if has_unsafe_path_component(Path::new(member))
                || !is_safe_symlink_target(Path::new(member), Path::new(target))
            {
                return Err(format!(
                    "归档包含越界符号链接（已拦截）: {member} -> {target}"
                ));
            }
        }
    }

    let status = std::process::Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .status()
        .map_err(|e| format!("解压归档失败: {e}"))?;
    if !status.success() {
        return Err(format!("tar 解压退出码异常: {status}"));
    }
    Ok(())
}

fn parse_symlink_from_tar_verbose(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('l') {
        return None;
    }
    let (lhs, target) = trimmed.rsplit_once(" -> ")?;
    let member = lhs.split_whitespace().next_back()?;
    Some((member, target.trim()))
}

pub(crate) fn is_safe_symlink_target(member: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut stack: Vec<String> = Vec::new();
    if let Some(parent) = member.parent() {
        for c in parent.components() {
            if let Component::Normal(s) = c {
                stack.push(s.to_string_lossy().into_owned());
            }
        }
    }
    for c in target.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return false;
                }
            }
            Component::Normal(s) => stack.push(s.to_string_lossy().into_owned()),
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

pub(crate) fn has_unsafe_path_component(p: &Path) -> bool {
    p.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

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
