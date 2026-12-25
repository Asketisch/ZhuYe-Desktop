//! 共享内存文件安全打开辅助：Unix 下强制 `0o600` 权限与 `O_NOFOLLOW` 防软链劫持。

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(unix)]
const fn o_nofollow_flag() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    {
        0x0100
    }
    #[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
    {
        0o100000
    }
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0o400000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        target_os = "linux"
    )))]
    {
        0
    }
}

#[cfg(unix)]
fn ensure_not_symlink(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("SHM 路径不得为符号链接: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// 创建或截断共享内存文件（Unix 下强制 `0o600` 与 `O_NOFOLLOW`）。
pub(super) fn open_shm_create(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        ensure_not_symlink(path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(o_nofollow_flag())
            .open(path)?;
        // 修复原因/依据：若文件已存在，`OpenOptions::mode` 不会收紧旧权限，必须显式设为 0o600。
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }
}

/// 读写打开已有共享内存文件（Unix 下强制 `O_NOFOLLOW`）。
pub(super) fn open_shm_rw(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        ensure_not_symlink(path)?;
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(o_nofollow_flag())
            .open(path)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new().read(true).write(true).open(path)
    }
}

/// 只读打开已有共享内存文件（Unix 下强制 `O_NOFOLLOW`）。
pub(super) fn open_shm_ro(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        ensure_not_symlink(path)?;
        OpenOptions::new()
            .read(true)
            .custom_flags(o_nofollow_flag())
            .open(path)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new().read(true).open(path)
    }
}
