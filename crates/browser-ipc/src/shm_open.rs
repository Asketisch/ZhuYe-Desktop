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

/// 通过易失读取将共享内存像素区拷贝到目标缓冲，避免在并发写入期间构造 `&[u8]` 引用引发理论 UB。
///
/// # Safety
/// 调用方须保证 `src..src + len` 位于有效只读映射范围内。
pub(super) unsafe fn volatile_copy_to_vec(src: *const u8, len: usize, dst: &mut Vec<u8>) {
    dst.clear();
    dst.reserve(len);
    let out = dst.as_mut_ptr();
    let mut off = 0usize;
    let word_bytes = std::mem::size_of::<u64>();
    if (src as usize).is_multiple_of(word_bytes) {
        let aligned_end = len & !(word_bytes - 1);
        while off < aligned_end {
            let word = unsafe { std::ptr::read_volatile(src.add(off).cast::<u64>()) };
            unsafe { std::ptr::write_unaligned(out.add(off).cast::<u64>(), word) };
            off += word_bytes;
        }
    }
    while off < len {
        let byte = unsafe { std::ptr::read_volatile(src.add(off)) };
        unsafe { std::ptr::write(out.add(off), byte) };
        off += 1;
    }
    // Safety: 0..len 已由上方循环全部写入初始化，且 dst 容量 >= len。
    unsafe { dst.set_len(len) };
}

/// 尝试清理已淘汰的旧代际共享内存文件；若已删除或不存在则返回 `true`。
pub(super) fn try_remove_stale(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(err) => err.kind() == io::ErrorKind::NotFound,
    }
}

pub(super) fn compute_layout(slot_capacity: usize) -> io::Result<(usize, usize, usize, u32)> {
    use super::{SHM_HEADER_BYTES, SHM_SLOT_COUNT, SHM_SLOT_HEADER_BYTES};
    // 修复原因/依据：每槽 SlotHeader 含 AtomicU64，若单槽容量非 8 字节倍数会导致后续槽位头部未对齐 panic/UB。
    let raw_cap = slot_capacity.max(4096);
    let cap = raw_cap
        .checked_next_multiple_of(std::mem::size_of::<u64>())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "SHM 单槽容量对齐溢出"))?;
    let cap_u32 = u32::try_from(cap).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("SHM 单槽容量超出 u32 上限: {cap}"),
        )
    })?;
    let slot_stride = SHM_SLOT_HEADER_BYTES
        .checked_add(cap)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "SHM 槽跨度溢出"))?;
    let total = SHM_HEADER_BYTES
        .checked_add(
            slot_stride
                .checked_mul(SHM_SLOT_COUNT)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "SHM 总长溢出"))?,
        )
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "SHM 总长溢出"))?;
    Ok((cap, slot_stride, total, cap_u32))
}

pub(super) fn next_shm_generation_path(base_path: &Path, generation: u64) -> std::path::PathBuf {
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("tab");
    match base_path.extension().and_then(|s| s.to_str()) {
        Some(ext) if !ext.is_empty() => parent.join(format!("{stem}.g{generation}.{ext}")),
        _ => parent.join(format!("{stem}.g{generation}")),
    }
}
