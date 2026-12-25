//! 归档安全校验与解压（防 zip-slip、硬链、路径穿越及越界软链接，支持纯 Rust 流式解压 `.tar.gz`/`.tgz`）。

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

/// 归档成员单文件解压上限（256 MiB，防压缩炸弹）。
const MAX_ARCHIVE_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 归档总解压体积上限（1 GiB，防压缩炸弹）。
const MAX_ARCHIVE_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

/// 严格校验归档成员路径、硬链接与软链接目标后再解压；`.tar.gz`/`.tgz`/`.tar` 走纯 Rust 单遍流式安全解压，
/// `.tar.xz`/`.zst` 等格式回退系统 `tar` 校验后解压。
pub fn extract_tar_archive_safely(archive: &Path, dest: &Path) -> Result<(), String> {
    if is_gzip_tar(archive) || is_plain_tar_ext(archive) {
        return extract_tar_pure_rust(archive, dest);
    }
    extract_tar_archive_with_bin(Path::new("tar"), archive, dest)
}

fn is_gzip_tar(archive: &Path) -> bool {
    let Ok(mut f) = File::open(archive) else {
        return false;
    };
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b]
}

fn is_plain_tar_ext(archive: &Path) -> bool {
    archive
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tar"))
}

fn extract_tar_pure_rust(archive: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败: {e}"))?;
    let canon_dest = dest
        .canonicalize()
        .map_err(|e| format!("规范化解压目录失败: {e}"))?;
    let file = File::open(archive).map_err(|e| format!("打开归档失败: {e}"))?;
    let reader = BufReader::new(file);
    if is_gzip_tar(archive) {
        let gz = flate2::read::GzDecoder::new(reader);
        unpack_tar_reader(gz, &canon_dest)
    } else {
        unpack_tar_reader(reader, &canon_dest)
    }
}

fn unpack_tar_reader<R: Read>(reader: R, canon_dest: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    // 禁止保留归档内的属主与 SUID/SGID 等特殊权限位，避免权限提升。
    archive.set_preserve_permissions(false);
    archive.set_preserve_mtime(true);
    archive.set_unpack_xattrs(false);

    let entries = archive
        .entries()
        .map_err(|e| format!("读取 tar 归档条目失败: {e}"))?;
    let mut total_bytes: u64 = 0;
    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("解析 tar 归档条目失败: {e}"))?;
        let rel = entry
            .path()
            .map_err(|e| format!("读取 tar 条目路径失败: {e}"))?
            .into_owned();
        if has_unsafe_path_component(&rel) {
            return Err(format!("归档包含非法路径条目（已拦截）: {}", rel.display()));
        }
        let clean_rel = clean_relative_path(&rel);
        if clean_rel.as_os_str().is_empty() {
            continue;
        }
        ensure_no_symlink_ancestors(canon_dest, &clean_rel)?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_hard_link() {
            return Err(format!("归档包含硬链接（已拦截）: {}", clean_rel.display()));
        }
        if entry_type.is_symlink() {
            let target = entry
                .link_name()
                .map_err(|e| format!("读取符号链接目标失败: {e}"))?
                .ok_or_else(|| format!("符号链接缺少目标: {}", clean_rel.display()))?;
            if !is_safe_symlink_target(&clean_rel, &target) {
                return Err(format!(
                    "归档包含越界符号链接（已拦截）: {} -> {}",
                    clean_rel.display(),
                    target.display()
                ));
            }
            let dest_path = canon_dest.join(&clean_rel);
            if let Some(parent) = dest_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建软链父目录失败: {e}"))?;
            }
            let _ = std::fs::remove_file(&dest_path);
            create_symlink_entry(&target, &dest_path)?;
            continue;
        }
        if !(entry_type.is_file() || entry_type.is_dir()) {
            return Err(format!(
                "归档包含不支持的特殊文件类型 ({:?}): {}",
                entry_type,
                clean_rel.display()
            ));
        }
        let target_path = canon_dest.join(&clean_rel);
        // 若目标已作为符号链接存在，解包前先移除，防止覆写链接指向的目标。
        if let Ok(meta) = std::fs::symlink_metadata(&target_path)
            && meta.file_type().is_symlink()
        {
            let _ = std::fs::remove_file(&target_path);
        }
        if entry_type.is_dir() {
            std::fs::create_dir_all(&target_path)
                .map_err(|e| format!("创建 tar 目录 {} 失败: {e}", clean_rel.display()))?;
            continue;
        }
        // 修复原因/依据：先验头部声明尺寸再用 take(limit + 1) 流式拷贝，防止伪造头部或压缩炸弹耗尽磁盘。
        let hdr_size = entry.header().size().unwrap_or(0);
        if hdr_size > MAX_ARCHIVE_FILE_BYTES {
            return Err(format!(
                "tar 归档单文件超出解压上限（{hdr_size} > {MAX_ARCHIVE_FILE_BYTES} 字节）: {}",
                clean_rel.display()
            ));
        }
        if total_bytes.saturating_add(hdr_size) > MAX_ARCHIVE_TOTAL_BYTES {
            return Err(format!(
                "tar 归档总解压体积超出上限（>{MAX_ARCHIVE_TOTAL_BYTES} 字节）"
            ));
        }
        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建文件父目录失败: {e}"))?;
        }
        let is_exec = entry.header().mode().ok().is_some_and(|m| m & 0o111 != 0);
        let mut out_opts = std::fs::OpenOptions::new();
        out_opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            out_opts.mode(if is_exec { 0o755 } else { 0o644 });
        }
        #[cfg(not(unix))]
        let _ = is_exec;
        let mut out_file = out_opts
            .open(&target_path)
            .map_err(|e| format!("创建解压文件 {} 失败: {e}", clean_rel.display()))?;
        let mut limited = (&mut entry).take(MAX_ARCHIVE_FILE_BYTES + 1);
        let copied = std::io::copy(&mut limited, &mut out_file).map_err(|e| {
            let _ = std::fs::remove_file(&target_path);
            format!("解压 tar 条目 {} 失败: {e}", clean_rel.display())
        })?;
        if copied > MAX_ARCHIVE_FILE_BYTES {
            let _ = std::fs::remove_file(&target_path);
            return Err(format!(
                "tar 归档单文件实际解压超出上限（>{MAX_ARCHIVE_FILE_BYTES} 字节）: {}",
                clean_rel.display()
            ));
        }
        total_bytes = total_bytes.saturating_add(copied);
        if total_bytes > MAX_ARCHIVE_TOTAL_BYTES {
            let _ = std::fs::remove_file(&target_path);
            return Err(format!(
                "tar 归档总解压体积超出上限（{total_bytes} > {MAX_ARCHIVE_TOTAL_BYTES} 字节）"
            ));
        }
    }
    Ok(())
}

fn clean_relative_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        if let Component::Normal(s) = c {
            out.push(s);
        }
    }
    out
}

fn ensure_no_symlink_ancestors(root: &Path, rel: &Path) -> Result<(), String> {
    let mut cur = root.to_path_buf();
    let comps: Vec<_> = rel.components().collect();
    for comp in comps.iter().take(comps.len().saturating_sub(1)) {
        let Component::Normal(seg) = comp else {
            continue;
        };
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "归档试图经由已存在的符号链接父目录写入（已拦截）: {}",
                    rel.display()
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("校验解压父目录失败: {e}")),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn create_symlink_entry(target: &Path, link_path: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link_path).map_err(|e| format!("创建安全符号链接失败: {e}"))
}

#[cfg(windows)]
fn create_symlink_entry(_target: &Path, link_path: &Path) -> Result<(), String> {
    Err(format!(
        "Windows 平台不支持解压符号链接条目（已拦截）: {}",
        link_path.display()
    ))
}

/// 构造在 Windows 下隐藏控制台窗口的外部解包命令。
fn no_window_std_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    crate::win_process::apply_windows_no_window_std(&mut cmd);
    cmd
}

fn extract_tar_archive_with_bin(tar_bin: &Path, archive: &Path, dest: &Path) -> Result<(), String> {
    let list = no_window_std_command(tar_bin)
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

    let names = no_window_std_command(tar_bin)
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
        let trimmed = verbose_line.trim_start();
        if trimmed.starts_with('h') || trimmed.contains(" link to ") {
            return Err(format!("归档包含硬链接（已拦截）: {trimmed}"));
        }
        if let Some((member, target)) = parse_symlink_from_tar_verbose(verbose_line, &entry_names)
            && (has_unsafe_path_component(Path::new(member))
                || !is_safe_symlink_target(Path::new(member), Path::new(target)))
        {
            return Err(format!(
                "归档包含越界符号链接（已拦截）: {member} -> {target}"
            ));
        }
    }

    let status = no_window_std_command(tar_bin)
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .status()
        .map_err(|e| format!("解压归档失败: {e}"))?;
    if !status.success() {
        return Err(format!("tar 解压退出码异常: {status}"));
    }
    enforce_dir_total_size(dest, MAX_ARCHIVE_TOTAL_BYTES)?;
    Ok(())
}

/// 校验并安全解压 `.zip` 归档到目标目录（优先走系统 `bsdtar`，Windows Git Bash 下回退 `%SystemRoot%\System32\tar.exe`，最后回退 `unzip`）。
pub fn extract_zip_archive_safely(archive: &Path, dest: &Path) -> Result<(), String> {
    if extract_tar_archive_with_bin(Path::new("tar"), archive, dest).is_ok() {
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
    let verbose = no_window_std_command("unzip")
        .arg("-Z")
        .arg(archive)
        .output()
        .map_err(|e| format!("无法校验 zip 归档成员: {e}"))?;
    // 校验命令本身失败时 fail-closed 拒绝解压，绝不跳过符号链接检查。
    if !verbose.status.success() {
        return Err(format!(
            "校验 zip 归档属性失败（已拦截）: {}",
            String::from_utf8_lossy(&verbose.stderr)
        ));
    }
    for line in String::from_utf8_lossy(&verbose.stdout).lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('l') || trimmed.starts_with('h') {
            return Err(format!("zip 归档包含链接条目（已拦截）: {line}"));
        }
    }
    let list = no_window_std_command("unzip")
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
    enforce_unzip_size_limits(&verbose.stdout)?;
    let status = no_window_std_command("unzip")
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
    enforce_dir_total_size(dest, MAX_ARCHIVE_TOTAL_BYTES)?;
    Ok(())
}

fn enforce_unzip_size_limits(verbose_stdout: &[u8]) -> Result<(), String> {
    let mut total: u64 = 0;
    for line in String::from_utf8_lossy(verbose_stdout).lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // `unzip -Z` 输出第 4 列为未压缩字节数（如 `-rw-r--r-- 3.0 unx 1234 tx ...`）。
        if fields.len() >= 4
            && let Ok(sz) = fields[3].parse::<u64>()
        {
            if sz > MAX_ARCHIVE_FILE_BYTES {
                return Err(format!(
                    "zip 归档单文件超出解压上限（{sz} > {MAX_ARCHIVE_FILE_BYTES} 字节）"
                ));
            }
            total = total.saturating_add(sz);
            if total > MAX_ARCHIVE_TOTAL_BYTES {
                return Err(format!(
                    "zip 归档总解压体积超出上限（{total} > {MAX_ARCHIVE_TOTAL_BYTES} 字节）"
                ));
            }
        }
    }
    Ok(())
}

fn enforce_dir_total_size(root: &Path, max_total: u64) -> Result<(), String> {
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(item.path());
            } else {
                if meta.len() > MAX_ARCHIVE_FILE_BYTES {
                    return Err(format!(
                        "解压文件超出体积上限（{} > {MAX_ARCHIVE_FILE_BYTES} 字节）",
                        item.path().display()
                    ));
                }
                total = total.saturating_add(meta.len());
                if total > max_total {
                    return Err(format!(
                        "解压目录总体积超出上限（{total} > {max_total} 字节）"
                    ));
                }
            }
        }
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

/// 检测路径是否包含 `..` / 根目录 / 盘符前缀 / 反斜杠等越界组件。
pub fn has_unsafe_path_component(p: &Path) -> bool {
    if p.as_os_str().as_encoded_bytes().contains(&b'\\') {
        return true;
    }
    p.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}
