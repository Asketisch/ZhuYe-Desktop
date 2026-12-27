use super::*;

#[test]
fn shm_triple_buffer_writes_and_reads_all_three_slots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tab.shm");
    let mut writer = ShmTripleBufferWriter::create(&path, 16 * 16 * 4).unwrap();
    let reader = ShmTripleBufferReader::open(&path).unwrap();

    assert!(reader.read_if_newer(0).is_none());

    for step in 1u8..=4 {
        let frame = vec![step; 2 * 2 * 4];
        let seq = writer.write_bgra(2, 2, 2.0, &frame).unwrap();
        assert_eq!(seq, u64::from(step));
        let got = reader.read_if_newer(u64::from(step - 1)).unwrap();
        assert_eq!(got.seq, u64::from(step));
        assert_eq!(got.width, 2);
        assert_eq!(got.height, 2);
        assert_eq!(got.scale_factor, 2.0);
        assert_eq!(got.bgra, frame);
        assert!(reader.read_if_newer(seq).is_none());
    }
}

#[test]
fn shm_triple_buffer_rejects_oversized_and_overflow_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("small.shm");
    let mut writer = ShmTripleBufferWriter::create(&path, 4096).unwrap();
    let big = vec![1u8; 64 * 64 * 4];
    assert!(writer.write_bgra(64, 64, 1.0, &big).is_err());
    // 像素乘法溢出不可绕过边界检查。
    assert!(writer.write_bgra(u32::MAX, 2, 1.0, &[]).is_err());
}

#[test]
fn shm_triple_buffer_grows_dynamically_for_oversized_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grow.shm");
    let mut writer = ShmTripleBufferWriter::create(&path, 4096).unwrap();
    assert!(writer.slot_capacity() >= 4096);

    // 128x128x4 = 65536 > 4096，模拟 4K+ 高分屏超出初始槽容量的动态扩容写入。
    let hi_res = vec![0xABu8; 128 * 128 * 4];
    let seq = writer.grow_and_write_bgra(128, 128, 2.0, &hi_res).unwrap();
    assert_eq!(seq, 1);
    assert_ne!(writer.path(), path);
    assert!(writer.slot_capacity() >= hi_res.len());

    let reader = ShmTripleBufferReader::open(writer.path()).unwrap();
    let frame = reader.read_if_newer(0).expect("扩容后的 SHM 帧应可读");
    assert_eq!((frame.width, frame.height, frame.seq), (128, 128, 1));
    assert_eq!(frame.scale_factor, 2.0);
    assert_eq!(frame.bgra, hi_res);
}

#[test]
fn shm_triple_buffer_cleans_stale_generations_and_reads_unaligned_slots() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gen.shm");
    // 使用非 8 字节对齐容量（4097 -> 对齐至 4104），先用 64x64x4 触发 .g1，再用 128x128x4 触发 .g2 并验证 .g1 被回收。
    let mut writer = ShmTripleBufferWriter::create(&path, 4097).unwrap();
    let frame1 = vec![0x3Cu8; 64 * 64 * 4];
    writer.grow_and_write_bgra(64, 64, 1.0, &frame1).unwrap();
    let gen1_path = writer.path().to_path_buf();
    assert_ne!(gen1_path, path);
    assert!(gen1_path.exists());

    // 二次扩容至更大代际后，旧代际 `.g1` 应被立即回收（无读端映射占用）。
    let frame2 = vec![0x5Au8; 128 * 128 * 4];
    writer.grow_and_write_bgra(128, 128, 1.0, &frame2).unwrap();
    let gen2_path = writer.path().to_path_buf();
    assert_ne!(gen1_path, gen2_path);
    assert!(!gen1_path.exists(), "旧代际 .g1 文件应在扩容后被清理");

    let reader = ShmTripleBufferReader::open(&gen2_path).unwrap();
    let got = reader.read_if_newer(0).unwrap();
    assert_eq!(got.bgra, frame2);

    // 验证请求非 8 字节对齐容量（4097）时自动对齐至 8 字节边界，避免 SlotHeader AtomicU64 错位。
    let unaligned_path = dir.path().join("unaligned.shm");
    let mut u_writer = ShmTripleBufferWriter::create(&unaligned_path, 4097).unwrap();
    assert_eq!(u_writer.slot_capacity() % 8, 0);
    let small = vec![0x7Eu8; 4 * 4 * 4];
    u_writer.write_bgra(4, 4, 1.0, &small).unwrap();
    u_writer.write_bgra(4, 4, 1.0, &small).unwrap();
    let u_reader = ShmTripleBufferReader::open(&unaligned_path).unwrap();
    assert_eq!(u_reader.read_if_newer(0).unwrap().bgra, small);

    // 直接覆盖 volatile_copy_to_vec 非 8 字节对齐源地址与非 8 倍数长度回退分支。
    let src: Vec<u8> = (0u8..37).collect();
    let mut dst = Vec::new();
    unsafe {
        shm_open::volatile_copy_to_vec(src.as_ptr().add(1), 19, &mut dst);
    }
    assert_eq!(dst, &src[1..20]);
    unsafe {
        shm_open::volatile_copy_to_vec(src.as_ptr(), 21, &mut dst);
    }
    assert_eq!(dst, &src[..21]);
}
