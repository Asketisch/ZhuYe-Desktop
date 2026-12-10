//! 归档安全校验与解压（防 zip-slip、路径穿越及越界软链接，支持含空格成员路径）。

use std::path::{Component, Path};

/// 严格校验归档成员路径与软链接目标后再由 `tar` 解压（支持 `.tar.*` 及 `bsdtar` 兼容格式），防范 zip-slip 与符号链接越界逃逸。
pub fn extract_tar_archive_safely(archive: &Path, dest: &Path) -> Result<(), String> {
    extract_tar_archive_with_bin(Path::new("tar"), archive, dest)
}

fn extract_tar_archive_with_bin(tar_bin: &Path, archive: &Path, dest: &Path) -> Result<(), String> {
    let list = std::process::Command::new(tar_bin)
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

    let names = std::process::Command::new(tar_bin)
        .arg("-tf")
        .arg(archive)
        .output()
        .map_err(|e| format!("读取归档文件名失败: {e}"))?;
    if !names.status.success() {
        return Err("读取归档成员清单失败".to_string());
    }
    let names_stdout = String::from_utf8_lossy(&names.stdout);
    let entry_names: Vec<&str> = names_stdout
        .lines()
        .map(str::trim_end)
        .filter(|s| !s.is_empty())
        .collect();
    for entry in &entry_names {
        if has_unsafe_path_component(Path::new(entry)) {
            return Err(format!("归档包含非法路径条目（已拦截）: {entry}"));
        }
    }
    for verbose_line in String::from_utf8_lossy(&list.stdout).lines() {
        if let Some((member, target)) = parse_symlink_from_tar_verbose(verbose_line, &entry_names)
            && (has_unsafe_path_component(Path::new(member))
                || !is_safe_symlink_target(Path::new(member), Path::new(target)))
        {
            return Err(format!(
                "归档包含越界符号链接（已拦截）: {member} -> {target}"
            ));
        }
    }

    let status = std::process::Command::new(tar_bin)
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

/// 校验并安全解压 `.zip` 归档到目标目录（优先走系统 `bsdtar`，Windows Git Bash 下回退 `%SystemRoot%\System32\tar.exe`，最后回退 `unzip`）。
pub fn extract_zip_archive_safely(archive: &Path, dest: &Path) -> Result<(), String> {
    if extract_tar_archive_safely(archive, dest).is_ok() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(sys_root) = std::env::var_os("SystemRoot") {
            let win_bsdtar = std::path::PathBuf::from(sys_root)
                .join("System32")
                .join("tar.exe");
            if win_bsdtar.is_file()
                && extract_tar_archive_with_bin(&win_bsdtar, archive, dest).is_ok()
            {
                return Ok(());
            }
        }
    }
    let verbose = std::process::Command::new("unzip")
        .arg("-Z")
        .arg(archive)
        .output()
        .map_err(|e| format!("无法校验 zip 归档成员: {e}"))?;
    if verbose.status.success() {
        for line in String::from_utf8_lossy(&verbose.stdout).lines() {
            if line.trim_start().starts_with('l') {
                return Err(format!("zip 归档包含符号链接（已拦截）: {line}"));
            }
        }
    }
    let list = std::process::Command::new("unzip")
        .arg("-Z")
        .arg("-1")
        .arg(archive)
        .output()
        .map_err(|e| format!("无法读取 zip 归档成员列表: {e}"))?;
    if !list.status.success() {
        return Err(format!(
            "读取 zip 归档清单失败: {}",
            String::from_utf8_lossy(&list.stderr)
        ));
    }
    for entry in String::from_utf8_lossy(&list.stdout).lines() {
        if has_unsafe_path_component(Path::new(entry)) {
            return Err(format!("zip 归档包含非法路径条目（已拦截）: {entry}"));
        }
    }
    let status = std::process::Command::new("unzip")
        .arg("-q")
        .arg("-o")
        .arg(archive)
        .arg("-d")
        .arg(dest)
        .status()
        .map_err(|e| format!("执行 unzip 解压失败: {e}"))?;
    if !status.success() {
        return Err(format!("unzip 解压退出码异常: {status}"));
    }
    Ok(())
}

pub(crate) fn parse_symlink_from_tar_verbose<'a>(
    line: &'a str,
    entry_names: &[&str],
) -> Option<(&'a str, &'a str)> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('l') {
        return None;
    }
    let (lhs, target) = trimmed.rsplit_once(" -> ")?;
    let lhs_trimmed = lhs.trim_end();
    // 优先匹配 `tar -tf` 给出的完整成员名（兼容含空格路径，如 macOS Framework）。
    let matched = entry_names
        .iter()
        .filter(|name| {
            lhs_trimmed.ends_with(**name)
                && lhs_trimmed[..lhs_trimmed.len() - name.len()]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace)
        })
        .max_by_key(|name| name.len());
    let member = if let Some(name) = matched {
        &lhs_trimmed[lhs_trimmed.len() - name.len()..]
    } else {
        lhs_trimmed.split_whitespace().next_back()?
    };
    Some((member, target.trim()))
}

/// 检查相对软链接目标是否停留在解压根目录下，禁止绝对路径或逃逸到上层目录。
pub fn is_safe_symlink_target(member: &Path, target: &Path) -> bool {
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

/// 检测路径是否包含 `..` / 根目录 / 盘符前缀等越界组件。
pub fn has_unsafe_path_component(p: &Path) -> bool {
    p.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}
