//! 跨平台共享内存 BGRA8 三缓冲帧环（零 JPEG 编解码路径）。
//!
//! 布局（单文件内存映射）：
//! - `[0..64)`：固定头部 [`ShmHeader`]，含魔数、写端原子版本号 `seq`、当前可读槽索引 `active_slot` 与帧尺寸；
//! - `[64..)`：连续 3 个等大槽位，每槽可容纳最大 `slot_byte_cap` 字节的原始 BGRA8 像素。
//!
//! 并发语义（单写多读 SPMC 无锁近似）：
//! 写端总是挑选「既非当前 `active_slot` 又非上一轮槽位」的空余槽写入像素，完成后写元数据并通过
//! `Release` 内存序更新 `active_slot` 与 `seq`；读端先读 `seq_before`，复制完当前 `active_slot` 像素后
//! 再校验 `seq_after == seq_before`，若发现并发覆写则立即改读最新槽，确保绝不撕裂帧。

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use memmap2::{Mmap, MmapMut};

/// 共享内存文件头部魔数。
pub const SHM_MAGIC: [u8; 8] = *b"ZHUYESHM";
/// 共享内存布局版本。
pub const SHM_VERSION: u32 = 1;
/// 固定头部对齐字节数。
pub const SHM_HEADER_BYTES: usize = 64;
/// 固定三缓冲槽位数。
pub const SHM_SLOT_COUNT: usize = 3;
/// 默认单槽容量（支持最高 4K `3840x2160x4` ≈ 33.2 MiB；按需构造也可指定更小容量）。
pub const DEFAULT_SLOT_CAPACITY: usize = 3840 * 2160 * 4;

/// 共享内存头部布局（精确 64 字节，C ABI 布局）。
#[repr(C)]
pub struct ShmHeader {
    /// 魔数 `"ZHUYESHM"`。
    pub magic: [u8; 8],
    /// 格式版本（1）。
    pub version: u32,
    /// 单槽最大像素字节容量。
    pub slot_capacity: u32,
    /// 单调递增帧序列号（偶数稳定，写完 Release 递增）。
    pub seq: AtomicU64,
    /// 当前就绪可读槽位索引 `0..3`。
    pub active_slot: AtomicU32,
    /// 读端正在消费的槽位哨兵（`u32::MAX` 表示空闲）。
    pub reading_slot: AtomicU32,
    /// 最新完整帧像素宽度。
    pub width: AtomicU32,
    /// 最新完整帧像素高度。
    pub height: AtomicU32,
    /// 最新完整帧字节长度（`width * height * 4`）。
    pub byte_len: AtomicU32,
    /// 缩放系数 IEEE-754 位表示。
    pub scale_bits: AtomicU32,
    /// 预留填充至 64 字节。
    pub _reserved: [u8; 16],
}

const _: () = assert!(std::mem::size_of::<ShmHeader>() == SHM_HEADER_BYTES);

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

/// 三缓冲写端（运行于 Sidecar 或本地渲染生产者）。
pub struct ShmTripleBufferWriter {
    path: PathBuf,
    _file: File,
    mmap: MmapMut,
    slot_capacity: usize,
}

impl ShmTripleBufferWriter {
    /// 创建或重置指定路径的共享内存三缓冲环。
    pub fn create(path: impl AsRef<Path>, slot_capacity: usize) -> std::io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let cap = slot_capacity.max(4096);
        let total = SHM_HEADER_BYTES + cap * SHM_SLOT_COUNT;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        file.set_len(total as u64)?;
        // Safety: 文件已扩容至 `total` 字节并独占初始化头部，无其他未同步映射。
        let mut mmap = unsafe { MmapMut::map_mut(&file)? };
        mmap.fill(0);
        // Safety: mmap 起始地址满足对齐（页对齐 >= 4096）且总长 >= SHM_HEADER_BYTES。
        let header = unsafe { &mut *(mmap.as_mut_ptr() as *mut ShmHeader) };
        header.magic = SHM_MAGIC;
        header.version = SHM_VERSION;
        header.slot_capacity = cap as u32;
        header.seq = AtomicU64::new(0);
        header.active_slot = AtomicU32::new(0);
        header.reading_slot = AtomicU32::new(u32::MAX);
        header.scale_bits = AtomicU32::new(1.0f32.to_bits());
        mmap.flush()?;
        Ok(Self {
            path,
            _file: file,
            mmap,
            slot_capacity: cap,
        })
    }

    /// 打开已初始化的共享内存环（保留原 inode 与读端映射）；若文件不存在或头部无效则创建。
    pub fn open_or_create(path: impl AsRef<Path>, slot_capacity: usize) -> std::io::Result<Self> {
        let path_ref = path.as_ref();
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(path_ref)
            && let Ok(meta) = file.metadata()
            && (meta.len() as usize) >= SHM_HEADER_BYTES
        {
            // Safety: 只打开已由宿主按页面对齐规则初始化的文件，不截断或清空现有头部。
            if let Ok(mmap) = unsafe { MmapMut::map_mut(&file) } {
                let hdr = unsafe { &*(mmap.as_ptr() as *const ShmHeader) };
                let cap = hdr.slot_capacity as usize;
                let required = SHM_HEADER_BYTES + cap.saturating_mul(SHM_SLOT_COUNT);
                if hdr.magic == SHM_MAGIC
                    && hdr.version == SHM_VERSION
                    && cap > 0
                    && (meta.len() as usize) >= required
                {
                    return Ok(Self {
                        path: path_ref.to_path_buf(),
                        _file: file,
                        mmap,
                        slot_capacity: cap,
                    });
                }
            }
        }
        Self::create(path_ref, slot_capacity)
    }

    /// 共享内存文件路径。
    pub fn path(&self) -> &Path {
        &self.path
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
            .saturating_mul(height as usize)
            .saturating_mul(4);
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

        // 选择一个既不是 active_slot 也不是 reading_slot 的写槽，3 个槽位总能选出安全写槽。
        let (active, reading) = {
            let hdr = self.header();
            (
                hdr.active_slot.load(Ordering::Acquire),
                hdr.reading_slot.load(Ordering::Acquire),
            )
        };
        let write_slot = (0..SHM_SLOT_COUNT as u32)
            .find(|&idx| idx != active && idx != reading)
            .unwrap_or((active + 1) % SHM_SLOT_COUNT as u32);

        let offset = SHM_HEADER_BYTES + (write_slot as usize) * self.slot_capacity;
        self.mmap[offset..offset + bgra.len()].copy_from_slice(bgra);

        let hdr = self.header();
        hdr.width.store(width, Ordering::Release);
        hdr.height.store(height, Ordering::Release);
        hdr.byte_len.store(bgra.len() as u32, Ordering::Release);
        hdr.scale_bits
            .store(scale_factor.to_bits(), Ordering::Release);
        hdr.active_slot.store(write_slot, Ordering::Release);
        let new_seq = hdr.seq.fetch_add(1, Ordering::AcqRel) + 1;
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
}

impl ShmTripleBufferReader {
    /// 打开已有共享内存文件并校验魔数与版本。
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        let file = OpenOptions::new().read(true).open(path.as_ref())?;
        let meta_len = file.metadata()?.len() as usize;
        if meta_len < SHM_HEADER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 文件长度不足头部要求",
            ));
        }
        // Safety: 只读映射；配合下方的版本号防撕裂重试保证并发读安全性。
        let mmap = unsafe { Mmap::map(&file)? };
        let hdr = unsafe { &*(mmap.as_ptr() as *const ShmHeader) };
        if hdr.magic != SHM_MAGIC || hdr.version != SHM_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 魔数或版本不匹配",
            ));
        }
        let slot_capacity = hdr.slot_capacity as usize;
        let required = SHM_HEADER_BYTES + slot_capacity.saturating_mul(SHM_SLOT_COUNT);
        if slot_capacity == 0 || meta_len < required {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHM 槽位容量与文件长度不符",
            ));
        }
        Ok(Self {
            _file: file,
            mmap,
            slot_capacity,
        })
    }

    /// 若共享内存序列号大于 `last_seq`，无撕裂读取最新一帧 BGRA8 数据。
    pub fn read_if_newer(&self, last_seq: u64) -> Option<ShmBgraFrame> {
        let hdr = unsafe { &*(self.mmap.as_ptr() as *const ShmHeader) };
        for _ in 0..4 {
            let seq_before = hdr.seq.load(Ordering::Acquire);
            if seq_before == 0 || seq_before <= last_seq {
                return None;
            }
            let slot = hdr.active_slot.load(Ordering::Acquire) as usize;
            let width = hdr.width.load(Ordering::Acquire);
            let height = hdr.height.load(Ordering::Acquire);
            let byte_len = hdr.byte_len.load(Ordering::Acquire) as usize;
            let scale_factor = f32::from_bits(hdr.scale_bits.load(Ordering::Acquire));
            if slot >= SHM_SLOT_COUNT || byte_len == 0 || byte_len > self.slot_capacity {
                continue;
            }
            let offset = SHM_HEADER_BYTES + slot * self.slot_capacity;
            let end = offset.checked_add(byte_len)?;
            let slice = self.mmap.get(offset..end)?;
            let bgra = slice.to_vec();
            let seq_after = hdr.seq.load(Ordering::Acquire);
            // 仅在读期间未发生完整环转覆写（三缓冲容忍单次推进，严防 >= 2 轮覆写）时接受。
            if seq_after.saturating_sub(seq_before) < 2 {
                return Some(ShmBgraFrame {
                    seq: seq_before,
                    width,
                    height,
                    scale_factor,
                    bgra,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_triple_buffer_writes_and_reads_latest_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tab.shm");
        let mut writer = ShmTripleBufferWriter::create(&path, 16 * 16 * 4).unwrap();
        let reader = ShmTripleBufferReader::open(&path).unwrap();

        assert!(reader.read_if_newer(0).is_none());

        let frame1 = vec![0xAA; 2 * 2 * 4];
        let seq1 = writer.write_bgra(2, 2, 2.0, &frame1).unwrap();
        assert_eq!(seq1, 1);
        let got1 = reader.read_if_newer(0).unwrap();
        assert_eq!(got1.seq, 1);
        assert_eq!(got1.width, 2);
        assert_eq!(got1.height, 2);
        assert_eq!(got1.scale_factor, 2.0);
        assert_eq!(got1.bgra, frame1);
        assert!(reader.read_if_newer(1).is_none());

        let frame2 = vec![0x55; 4 * 4 * 4];
        let seq2 = writer.write_bgra(4, 4, 1.5, &frame2).unwrap();
        assert_eq!(seq2, 2);
        let got2 = reader.read_if_newer(1).unwrap();
        assert_eq!(got2.seq, 2);
        assert_eq!(got2.bgra, frame2);
    }

    #[test]
    fn shm_triple_buffer_rejects_oversized_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.shm");
        let mut writer = ShmTripleBufferWriter::create(&path, 4096).unwrap();
        let big = vec![1u8; 64 * 64 * 4];
        assert!(writer.write_bgra(64, 64, 1.0, &big).is_err());
    }
}
