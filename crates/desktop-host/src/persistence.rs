//! 桌面状态文件的完整写入和替换。

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// 原子写入目标若已存在符号链接（或重解析点）时的处理策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkPolicy {
    /// 跟随目标符号链接，对所指向的真实文件执行原子替换（桌面状态文件默认）。
    FollowTarget,
    /// 不跟随符号链接，直接用新文件原子替换该符号链接路径本身，不修改原指向目标。
    ReplaceLink,
    /// 拒绝写入任何符号链接或重解析点（检查目标自身与直接父目录）。
    RejectLink,
}

/// 校验目标路径及其直接父目录不是符号链接或重解析点。
pub fn reject_links(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        reject_self_link(dir)?;
    }
    reject_self_link(path)
}

fn reject_self_link(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if is_link_or_reparse(&metadata) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("目标路径是符号链接，拒绝写入: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn is_link_or_reparse(metadata: &std::fs::Metadata) -> bool {
    let is_symlink = metadata.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        is_symlink || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        is_symlink
    }
}

/// 覆盖式原子写（默认跟随已有符号链接）：先把完整内容写进同目录临时文件，再替换目标。
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |file| file.write_all(content))
}

/// 按指定符号链接策略原子写入字节切片。
pub fn write_atomic_bytes(path: &Path, content: &[u8], symlink: SymlinkPolicy) -> io::Result<()> {
    write_atomic_with_policy(path, symlink, |file| file.write_all(content))
}

/// 写完整并同步临时文件后替换目标；现有符号链接继续指向原目标。
///
/// 直接 `fs::write` 会先截断目标：进程中途退出就留下半截文件；解析偏好时
/// 坏文件会被静默替换成默认值，用户数据就此丢失。这里失败即保留原文件。
pub fn write_atomic_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_with_policy(path, SymlinkPolicy::FollowTarget, write)
}

/// 按显式 [`SymlinkPolicy`] 原子写并 `sync_all` 临时文件后替换目标。
pub fn write_atomic_with_policy(
    path: &Path,
    symlink: SymlinkPolicy,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let target = match symlink {
        SymlinkPolicy::FollowTarget => match std::fs::symlink_metadata(path) {
            Ok(metadata) if is_link_or_reparse(&metadata) => path.canonicalize()?,
            Ok(_) => path.to_path_buf(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
            Err(error) => return Err(error),
        },
        SymlinkPolicy::ReplaceLink => path.to_path_buf(),
        SymlinkPolicy::RejectLink => {
            reject_links(path)?;
            path.to_path_buf()
        }
    };
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("state file has no parent directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) if !is_link_or_reparse(&metadata) => {
            if metadata.permissions().readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "state file is read-only",
                ));
            }
            // 原子重命名只看目录权限，这里额外确认目标本身可写。
            std::fs::OpenOptions::new().write(true).open(&target)?;
            temp.as_file().set_permissions(metadata.permissions())?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    persist_replace(temp, &target)?;
    Ok(())
}

/// 把临时文件换成目标。
///
/// Windows 的 `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` 要求目标当时没有
/// 打开的句柄。Defender / 索引器会在文件刚落盘后短暂持有它,直接报
/// os error 5。只对这一错误做短窗口重试;只读、磁盘满等不重试。
/// 注：本函数仅用于同步磁盘写入路径；在 Tokio 异步上下文中调用请经 `spawn_blocking` 执行，避免阻塞 worker 线程。
fn persist_replace(temp: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        let mut pending = Some(temp);
        let mut last = None;
        for attempt in 0..10 {
            let file = pending.take().expect("retry holds the temp file");
            match file.persist(target) {
                Ok(_) => return Ok(()),
                Err(error) if error.error.raw_os_error() == Some(5) => {
                    pending = Some(error.file);
                    last = Some(error.error);
                    if attempt < 9 {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                Err(error) => return Err(error.error),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("persist failed without error")))
    }
    #[cfg(not(windows))]
    {
        temp.persist(target)
            .map(|_| ())
            .map_err(|error| error.error)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use std::path::PathBuf;

    fn temp_path() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        (dir, path)
    }

    #[test]
    fn failed_write_preserves_original_and_removes_temporary_file() {
        let (dir, path) = temp_path();
        std::fs::write(&path, "original").unwrap();
        let error = write_atomic_with(&path, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("simulated write failure"))
        })
        .unwrap_err();
        assert!(error.to_string().contains("simulated write failure"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn write_replaces_content_and_leaves_no_temporary_file() {
        let (dir, path) = temp_path();
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn read_only_target_is_not_replaced() {
        let (_dir, path) = temp_path();
        std::fs::write(&path, "original").unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let error = write_atomic(&path, b"new").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        // 重命名只查目录权限：只读目标必须原样保留，不能被静默覆盖。
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    }

    #[cfg(unix)]
    #[test]
    fn write_preserves_symlink_and_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("actual.json");
        let link = dir.path().join("state.json");
        std::fs::write(&target, "original").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        symlink("actual.json", &link).unwrap();
        write_atomic(&link, b"updated").unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "updated");
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640,
            "atomic replace must not widen the file mode"
        );
    }

    #[cfg(unix)]
    #[test]
    fn replace_link_policy_swaps_symlink_without_mutating_target() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.txt");
        let link = dir.path().join("alias.txt");
        std::fs::write(&original, "keep-target").unwrap();
        symlink(&original, &link).unwrap();

        write_atomic_bytes(&link, b"replaced-link", SymlinkPolicy::ReplaceLink).unwrap();
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "keep-target");
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "replaced-link");
        assert!(
            !std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn reject_link_policy_refuses_symlink_file_or_parent() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("protected.txt");
        std::fs::write(&target, "untouched").unwrap();
        let link = dir.path().join("link.txt");
        symlink(&target, &link).unwrap();

        let err = write_atomic_bytes(&link, b"bad", SymlinkPolicy::RejectLink).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");

        let linked_dir = dir.path().join("sub");
        symlink(outside.path(), &linked_dir).unwrap();
        let err_dir = write_atomic_bytes(
            &linked_dir.join("nested.txt"),
            b"bad",
            SymlinkPolicy::RejectLink,
        )
        .unwrap_err();
        assert_eq!(err_dir.kind(), io::ErrorKind::InvalidInput);
    }
}
