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
