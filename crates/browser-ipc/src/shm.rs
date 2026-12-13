//! 跨平台共享内存 BGRA8 三缓冲帧环（零 JPEG 编解码路径）。
//!
//! 布局（单文件内存映射）：
//! - `[0..64)`：固定全局头部 [`ShmHeader`]，含魔数、版本、单槽容量、全局已发布帧号与最新可读槽索引；
//! - `[64..)`：连续 3 个等大槽位，每槽由 64 字节对齐的 [`SlotHeader`]（per-slot 奇偶 seqlock + 独立帧元数据）
//!   与紧随其后的 `slot_capacity` 字节原始 BGRA8 像素区组成。
//!
//! 并发语义（单写多读 SPMC 无锁 seqlock）：
//! 写端严格轮转 3 个物理槽位（绝不覆写当前正在展示的 `active_slot`），写入像素前将该槽 `seq` 置为奇数并执行
//! `SeqCst` 栅栏，写完元数据与像素后再 `Release` 置偶，最后发布 `active_slot` 与全局单调帧号 `global_seq`；
//! 读端仅当拷贝前后该槽偶版本号 `s1 == s2` 时才接受整帧，彻底消除撕裂读与 UB。

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

use memmap2::{Mmap, MmapMut};

/// 共享内存文件头部魔数。
pub const SHM_MAGIC: [u8; 8] = *b"ZHUYESHM";
/// 共享内存布局版本（v2 引入每槽独立 `SlotHeader` 与 seqlock）。
pub const SHM_VERSION: u32 = 2;
/// 固定全局头部对齐字节数。
pub const SHM_HEADER_BYTES: usize = 64;
/// 每槽前置元数据头部字节数（64 字节对齐，便于像素区 SIMD 拷贝）。
pub const SHM_SLOT_HEADER_BYTES: usize = 64;
/// 固定三缓冲槽位数。
pub const SHM_SLOT_COUNT: usize = 3;
/// 默认单槽容量（支持最高 4K `3840x2160x4` ≈ 33.2 MiB；按需构造也可指定更小容量）。
pub const DEFAULT_SLOT_CAPACITY: usize = 3840 * 2160 * 4;
/// 超高分辨率动态扩容时的单槽字节上限（256 MiB，足以覆盖 8K `7680x4320x4` 而不无限制分配）。
pub const MAX_DYNAMIC_SLOT_CAPACITY: usize = 256 * 1024 * 1024;

/// 共享内存全局头部布局（精确 64 字节，C ABI 布局）。
#[repr(C)]
pub struct ShmHeader {
    /// 魔数 `"ZHUYESHM"`。
    pub magic: [u8; 8],
    /// 格式版本（2）。
    pub version: u32,
    /// 单槽最大像素字节容量。
    pub slot_capacity: u32,
    /// 全局单调递增已发布帧序号（`0` 表示尚未写入任何帧）。
    pub seq: AtomicU64,
    /// 当前就绪可读槽位索引 `0..3`。
    pub active_slot: AtomicU32,
    /// 预留字段（对齐与未来扩展）。
    pub _reserved: [u8; 36],
}

/// 每槽独立元数据头部（精确 64 字节，seqlock 隔离保护同槽像素与维度元数据）。
#[repr(C)]
struct SlotHeader {
    /// Per-slot 奇偶 seqlock（`0` 未写，奇数写入中，偶数稳定可读）。
    seq: AtomicU64,
    /// 本槽对应的全局帧序号。
    frame_seq: AtomicU64,
    /// 本槽帧物理像素宽度。
    width: AtomicU32,
    /// 本槽帧物理像素高度。
    height: AtomicU32,
    /// 本槽帧字节长度（`width * height * 4`）。
    byte_len: AtomicU32,
    /// 缩放系数 IEEE-754 位表示。
    scale_bits: AtomicU32,
    _pad: [u8; 32],
}

const _: () = assert!(std::mem::size_of::<ShmHeader>() == SHM_HEADER_BYTES);
const _: () = assert!(std::mem::size_of::<SlotHeader>() == SHM_SLOT_HEADER_BYTES);

/// 读端解包后的原始 BGRA8 帧数据。
#[derive(Debug, Clone)]
pub struct ShmBgraFrame {
    /// 帧序列号。
    pub seq: u64,
    /// 物理像素宽度。
    pub width: u32,
    /// 物理像素高度。
    pub height: u32,
    /// 缩放系数。
    pub scale_factor: f32,
    /// 紧凑 BGRA8 像素字节（长度 `width * height * 4`）。
    pub bgra: Vec<u8>,
}

fn compute_layout(slot_capacity: usize) -> std::io::Result<(usize, usize, usize, u32)> {
    let cap = slot_capacity.max(4096);
    let cap_u32 = u32::try_from(cap).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("SHM 单槽容量超出 u32 上限: {cap}"),
        )
    })?;
    let slot_stride = SHM_SLOT_HEADER_BYTES
        .checked_add(cap)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "SHM 槽跨度溢出"))?;
    let total =
        SHM_HEADER_BYTES
            .checked_add(slot_stride.checked_mul(SHM_SLOT_COUNT).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "SHM 总长溢出")
            })?)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "SHM 总长溢出"))?;
    Ok((cap, slot_stride, total, cap_u32))
}

fn next_shm_generation_path(base_path: &Path, generation: u64) -> PathBuf {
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

/// 三缓冲写端（运行于 Sidecar 或本地渲染生产者）。
pub struct ShmTripleBufferWriter {
    base_path: PathBuf,
    path: PathBuf,
    generation: u64,
    _file: File,
    mmap: MmapMut,
    slot_capacity: usize,
    slot_stride: usize,
    next_slot: usize,
    local_seq: u64,
}

impl ShmTripleBufferWriter {
    /// 创建或重置指定路径的共享内存三缓冲环。
    pub fn create(path: impl AsRef<Path>, slot_capacity: usize) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (cap, slot_stride, total, cap_u32) = compute_layout(slot_capacity)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        file.set_len(total as u64)?;
        // Safety: 文件已扩容至 `total` 字节并独占初始化头部，无其他未同步映射。
        let mut mmap = unsafe { MmapMut::map_mut(&file)? };
        // 仅清零全局头部与三槽头部，避免上百 MiB 像素区急切零页缺页与同步 msync 开销。
        mmap[..SHM_HEADER_BYTES].fill(0);
        for slot in 0..SHM_SLOT_COUNT {
            let off = SHM_HEADER_BYTES + slot * slot_stride;
            mmap[off..off + SHM_SLOT_HEADER_BYTES].fill(0);
        }
        // Safety: mmap 起始地址页对齐（>= 4096）且总长 >= SHM_HEADER_BYTES。
        let header = unsafe { &mut *(mmap.as_mut_ptr() as *mut ShmHeader) };
        header.magic = SHM_MAGIC;
        header.version = SHM_VERSION;
        header.slot_capacity = cap_u32;
        header.seq = AtomicU64::new(0);
        header.active_slot = AtomicU32::new(0);
        fence(Ordering::Release);
        Ok(Self {
            base_path: path.clone(),
            path,
            generation: 0,
            _file: file,
            mmap,
            slot_capacity: cap,
            slot_stride,
            next_slot: 1 % SHM_SLOT_COUNT,
            local_seq: 0,
        })
    }

    /// 打开已初始化的共享内存环（保留原 inode 与读端映射）；若文件不存在或头部无效则创建。
    pub fn open_or_create(path: impl AsRef<Path>, slot_capacity: usize) -> std::io::Result<Self> {
        let path_ref = path.as_ref();
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(path_ref)
            && let Ok(meta) = file.metadata()
            && let Ok(meta_len) = usize::try_from(meta.len())
            && meta_len >= SHM_HEADER_BYTES
            && let Ok(mmap) = unsafe { MmapMut::map_mut(&file) }
        {
            let hdr = unsafe { &*(mmap.as_ptr() as *const ShmHeader) };
            let cap = hdr.slot_capacity as usize;
            if hdr.magic == SHM_MAGIC
                && hdr.version == SHM_VERSION
                && cap > 0
                && let Ok((valid_cap, slot_stride, required, _)) = compute_layout(cap)
                && valid_cap == cap
                && meta_len >= required
            {
                let local_seq = hdr.seq.load(Ordering::Acquire);
                let active = hdr.active_slot.load(Ordering::Acquire) as usize;
                let next_slot = (active + 1) % SHM_SLOT_COUNT;
                return Ok(Self {
                    base_path: path_ref.to_path_buf(),
                    path: path_ref.to_path_buf(),
                    generation: 0,
                    _file: file,
                    mmap,
                    slot_capacity: cap,
                    slot_stride,
                    next_slot,
                    local_seq,
                });
            }
        }
        Self::create(path_ref, slot_capacity)
    }

    /// 当前共享内存文件路径（若经历动态扩容则指向最新代际文件）。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 单槽最大像素字节容量。
    pub fn slot_capacity(&self) -> usize {
        self.slot_capacity
    }

    /// 写入一帧 BGRA8 像素；若帧尺寸超出当前槽容量但仍在 [`MAX_DYNAMIC_SLOT_CAPACITY`] 内，
    /// 则自动分配新代际共享内存环并切换路径后写入，避免 4K 以上高分屏渲染静默丢帧。
    pub fn grow_and_write_bgra(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
        bgra: &[u8],
    ) -> std::io::Result<u64> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "BGRA 帧尺寸溢出")
            })?;
        if expected > self.slot_capacity && width > 0 && height > 0 && bgra.len() == expected {
            if expected > MAX_DYNAMIC_SLOT_CAPACITY {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "BGRA 帧 {expected} bytes 超出动态共享内存上限 {MAX_DYNAMIC_SLOT_CAPACITY}"
                    ),
                ));
            }
            let next_cap = expected
                .checked_next_power_of_two()
                .unwrap_or(MAX_DYNAMIC_SLOT_CAPACITY)
                .clamp(expected, MAX_DYNAMIC_SLOT_CAPACITY);
            let next_gen = self.generation + 1;
            let next_path = next_shm_generation_path(&self.base_path, next_gen);
            let mut grown = Self::create(&next_path, next_cap)?;
            grown.base_path = self.base_path.clone();
            grown.generation = next_gen;
            #[cfg(unix)]
            if self.generation > 0 {
                let _ = std::fs::remove_file(&self.path);
            }
            *self = grown;
        }
        self.write_bgra(width, height, scale_factor, bgra)
    }

    /// 写入一帧 BGRA8 像素并原子切换活跃槽位，返回新帧序列号。
    pub fn write_bgra(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
        bgra: &[u8],
    ) -> std::io::Result<u64> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "BGRA 帧尺寸溢出")
            })?;
        let byte_len_u32 = u32::try_from(expected).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "BGRA 字节长超出 u32 上限")
        })?;
        if width == 0 || height == 0 || bgra.len() != expected || expected > self.slot_capacity {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "BGRA 帧尺寸非法或超出槽容量: {}x{} ({} bytes > cap {})",
                    width,
                    height,
                    bgra.len(),
                    self.slot_capacity
                ),
            ));
        }

        let active = self.header().active_slot.load(Ordering::Acquire) as usize;
        let mut write_slot = self.next_slot % SHM_SLOT_COUNT;
        if write_slot == active {
            write_slot = (write_slot + 1) % SHM_SLOT_COUNT;
        }
        self.next_slot = (write_slot + 1) % SHM_SLOT_COUNT;

        let new_seq = self.local_seq + 1;
        let safe_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };

        let slot_off = SHM_HEADER_BYTES + write_slot * self.slot_stride;
        let odd_seq = {
            // Safety: `slot_off` 按 64 字节边界对齐且位于映射区间内。
            let slot_hdr = unsafe { &*(self.mmap.as_ptr().add(slot_off) as *const SlotHeader) };
            let cur = slot_hdr.seq.load(Ordering::Relaxed);
            // 确保步入严格奇数写入态（若上一任写者异常退出留下奇数则平滑推进至下一奇数）。
            let odd = cur.wrapping_add(1) | 1;
            slot_hdr.seq.store(odd, Ordering::Release);
            fence(Ordering::SeqCst);
            slot_hdr.frame_seq.store(new_seq, Ordering::Relaxed);
            slot_hdr.width.store(width, Ordering::Relaxed);
            slot_hdr.height.store(height, Ordering::Relaxed);
            slot_hdr.byte_len.store(byte_len_u32, Ordering::Relaxed);
            slot_hdr
                .scale_bits
                .store(safe_scale.to_bits(), Ordering::Relaxed);
            odd
        };

        let px_off = slot_off + SHM_SLOT_HEADER_BYTES;
        self.mmap[px_off..px_off + bgra.len()].copy_from_slice(bgra);

        let mut done_seq = odd_seq.wrapping_add(1);
        if done_seq == 0 {
            done_seq = 2;
        }
        {
            let slot_hdr = unsafe { &*(self.mmap.as_ptr().add(slot_off) as *const SlotHeader) };
            slot_hdr.seq.store(done_seq, Ordering::Release);
        }
        let hdr = self.header();
        hdr.active_slot.store(write_slot as u32, Ordering::Release);
        hdr.seq.store(new_seq, Ordering::Release);
        self.local_seq = new_seq;
        Ok(new_seq)
    }

    fn header(&self) -> &ShmHeader {
        // Safety: mmap 生命周期长于 self，首地址页对齐且长度 >= SHM_HEADER_BYTES。
        unsafe { &*(self.mmap.as_ptr() as *const ShmHeader) }
    }
}

/// 三缓冲读端（运行于 GPUI 宿主进程，只读映射）。
pub struct ShmTripleBufferReader {
    _file: File,
    mmap: Mmap,
    slot_capacity: usize,
    slot_stride: usize,
}

impl ShmTripleBufferReader {
    /// 打开已有共享内存文件并校验魔数、版本与三槽边界。
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let file = OpenOptions::new().read(true).open(path.as_ref())?;
        let meta_len = usize::try_from(file.metadata()?.len()).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "SHM 文件长度超出地址空间")
        })?;
        if meta_len < SHM_HEADER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 文件长度不足头部要求",
            ));
        }
        // Safety: 只读映射；配合每槽 seqlock 奇偶校验保证并发读绝不撕裂。
        let mmap = unsafe { Mmap::map(&file)? };
        let hdr = unsafe { &*(mmap.as_ptr() as *const ShmHeader) };
        if hdr.magic != SHM_MAGIC || hdr.version != SHM_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 魔数或版本不匹配",
            ));
        }
        let cap = hdr.slot_capacity as usize;
        if cap == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 槽位容量不能为 0",
            ));
        }
        let (valid_cap, slot_stride, required, _) = compute_layout(cap).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "SHM 槽位容量布局溢出")
        })?;
        if valid_cap != cap || meta_len < required {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 槽位容量与文件长度不符",
            ));
        }
        Ok(Self {
            _file: file,
            mmap,
            slot_capacity: cap,
            slot_stride,
        })
    }

    /// 若共享内存序列号大于 `last_seq`，无撕裂读取最新一帧 BGRA8 数据到复用缓冲，
    /// 返回 `(frame_seq, width, height, scale_factor)`（零重复大块 Vec 分配）。
    pub fn read_into_if_newer(
        &self,
        last_seq: u64,
        dst: &mut Vec<u8>,
    ) -> Option<(u64, u32, u32, f32)> {
        let hdr = unsafe { &*(self.mmap.as_ptr() as *const ShmHeader) };
        let global_seq = hdr.seq.load(Ordering::Acquire);
        if global_seq == 0 || global_seq <= last_seq {
            return None;
        }

        for _ in 0..6 {
            let slot = hdr.active_slot.load(Ordering::Acquire) as usize;
            if slot >= SHM_SLOT_COUNT {
                std::hint::spin_loop();
                continue;
            }
            let slot_off = SHM_HEADER_BYTES + slot * self.slot_stride;
            // Safety: `slot < SHM_SLOT_COUNT` 且 `open` 已校验总映射长度覆盖全部槽位。
            let slot_hdr = unsafe { &*(self.mmap.as_ptr().add(slot_off) as *const SlotHeader) };
            let seq1 = slot_hdr.seq.load(Ordering::Acquire);
            if seq1 == 0 || (seq1 & 1) == 1 {
                std::hint::spin_loop();
                continue;
            }

            let frame_seq = slot_hdr.frame_seq.load(Ordering::Relaxed);
            let width = slot_hdr.width.load(Ordering::Relaxed);
            let height = slot_hdr.height.load(Ordering::Relaxed);
            let byte_len = slot_hdr.byte_len.load(Ordering::Relaxed) as usize;
            let scale_bits = slot_hdr.scale_bits.load(Ordering::Relaxed);

            let Some(expected) = (width as usize)
                .checked_mul(height as usize)
                .and_then(|px| px.checked_mul(4))
            else {
                std::hint::spin_loop();
                continue;
            };
            if width == 0
                || height == 0
                || byte_len == 0
                || byte_len != expected
                || byte_len > self.slot_capacity
            {
                std::hint::spin_loop();
                continue;
            }

            let px_off = slot_off + SHM_SLOT_HEADER_BYTES;
            let Some(slice) = self.mmap.get(px_off..px_off + byte_len) else {
                continue;
            };
            dst.clear();
            dst.extend_from_slice(slice);
            fence(Ordering::Acquire);
            let seq2 = slot_hdr.seq.load(Ordering::Relaxed);
            if seq1 == seq2 && frame_seq > last_seq {
                let scale = f32::from_bits(scale_bits);
                let scale_factor = if scale.is_finite() && scale > 0.0 {
                    scale
                } else {
                    1.0
                };
                return Some((frame_seq, width, height, scale_factor));
            }
            std::hint::spin_loop();
        }
        None
    }

    /// 若共享内存序列号大于 `last_seq`，无撕裂读取最新一帧 BGRA8 数据。
    pub fn read_if_newer(&self, last_seq: u64) -> Option<ShmBgraFrame> {
        let mut bgra = Vec::new();
        let (seq, width, height, scale_factor) = self.read_into_if_newer(last_seq, &mut bgra)?;
        Some(ShmBgraFrame {
            seq,
            width,
            height,
            scale_factor,
            bgra,
        })
    }
}

#[cfg(test)]
#[path = "shm_tests.rs"]
mod tests;
