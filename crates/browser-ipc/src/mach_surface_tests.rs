//! `mach_surface` 单元测试：验证同进程传帧、伪造口令拒绝、超长排空边界与多描述符释放。

use std::ffi::{c_int, c_uint};
use std::mem::size_of;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::sys::{
    MACH_MSG_PORT_DESCRIPTOR, MACH_MSGH_BITS_COMPLEX, MACH_PORT_RIGHT_RECEIVE, MAX_DRAIN_BYTES,
    MachMsgBody, MachMsgHeader, MachMsgPortDescriptor, collect_complex_msg_ports,
    compute_drain_len, mach_port_mod_refs, mach_task_self_,
};
use super::*;

unsafe extern "C" {
    fn mach_port_allocate(task: c_uint, right: u32, name: *mut c_uint) -> c_int;
    fn mach_port_insert_right(task: c_uint, name: c_uint, poly: c_uint, poly_poly: u32) -> c_int;
}

/// 生成供同进程或跨进程 Mach 传输测试使用的伪 Send Right（仅测试用）。
fn alloc_dummy_send_port() -> c_uint {
    let mut port: c_uint = 0;
    let kr = unsafe {
        mach_port_allocate(mach_task_self_, MACH_PORT_RIGHT_RECEIVE, &mut port);
        mach_port_insert_right(mach_task_self_, port, port, 20) // MAKE_SEND
    };
    let _ = kr;
    port
}

#[test]
fn mach_surface_channel_transfers_verifies_cookie_and_unblocks_on_close() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let svc = format!(
        "com.asketisch.zhuyedesktop.ipc.test.{}.{nanos}",
        std::process::id()
    );
    let server = Arc::new(MachSurfaceServer::bind(svc.clone(), 0x1122_3344_5566_7788).unwrap());
    let sender = MachSurfaceSender::connect(&svc, 0x1122_3344_5566_7788).unwrap();

    let dummy_recv = alloc_dummy_send_port();
    sender
        .send_surface_port(3, dummy_recv, 1280, 800, 2.0, 99)
        .unwrap();

    let MachRecvEvent::Frame(frame) = server.recv_frame(std::process::id()) else {
        panic!("同进程有效口令帧应接收成功");
    };
    assert_eq!(
        (frame.tab_slot, frame.width, frame.height, frame.seq),
        (3, 1280, 800, 99)
    );
    assert!((frame.scale_factor - 2.0).abs() < 0.01);
    deallocate_mach_port(frame.mach_port);

    // 伪造口令或错误 PID 必须被拒绝，且不会阻塞或泄漏端口。
    let bad_sender = MachSurfaceSender::connect(&svc, 0xDEAD_BEEF).unwrap();
    let dummy_bad = alloc_dummy_send_port();
    bad_sender
        .send_surface_port(3, dummy_bad, 64, 64, 1.0, 100)
        .unwrap();
    assert!(matches!(
        server.recv_frame(std::process::id()),
        MachRecvEvent::Rejected
    ));

    // 关闭接收端口应立刻解除阻塞线程等待。
    let srv_bg = Arc::clone(&server);
    let handle = std::thread::spawn(move || srv_bg.recv_frame(std::process::id()));
    std::thread::sleep(std::time::Duration::from_millis(20));
    server.close();
    assert!(matches!(handle.join().unwrap(), MachRecvEvent::Closed));

    unsafe {
        let _ = mach_port_mod_refs(mach_task_self_, dummy_recv, MACH_PORT_RIGHT_RECEIVE, -1);
        let _ = mach_port_mod_refs(mach_task_self_, dummy_bad, MACH_PORT_RIGHT_RECEIVE, -1);
    }
}

#[test]
fn drain_len_caps_at_hard_limit_and_collect_ports_clamps_bounds() {
    assert!(compute_drain_len(MAX_DRAIN_BYTES as u32, 0).is_none());
    let first = compute_drain_len(512, 0).expect("合法尺寸应可扩容");
    assert!((640..=MAX_DRAIN_BYTES).contains(&first));

    let hdr_sz = size_of::<MachMsgHeader>();
    let body_sz = size_of::<MachMsgBody>();
    let desc_sz = size_of::<MachMsgPortDescriptor>();
    let total = hdr_sz + body_sz + desc_sz * 2;
    let mut buf = vec![0u8; total];
    let hdr = MachMsgHeader {
        msgh_bits: MACH_MSGH_BITS_COMPLEX,
        msgh_size: total as u32,
        msgh_remote_port: 0,
        msgh_local_port: 0,
        msgh_voucher_port: 0,
        msgh_id: 1,
    };
    let body = MachMsgBody {
        // 故意宣称 10 个描述符，验证边界钳制仅读取缓冲区内的 2 个。
        msgh_descriptor_count: 10,
    };
    let d1 = MachMsgPortDescriptor {
        name: 101,
        pad1: 0,
        pad2: 0,
        disposition: 17,
        type_: MACH_MSG_PORT_DESCRIPTOR,
    };
    let d2 = MachMsgPortDescriptor {
        name: 202,
        pad1: 0,
        pad2: 0,
        disposition: 17,
        type_: MACH_MSG_PORT_DESCRIPTOR,
    };
    unsafe {
        std::ptr::write_unaligned(buf.as_mut_ptr().cast::<MachMsgHeader>(), hdr);
        std::ptr::write_unaligned(buf.as_mut_ptr().add(hdr_sz).cast::<MachMsgBody>(), body);
        std::ptr::write_unaligned(
            buf.as_mut_ptr()
                .add(hdr_sz + body_sz)
                .cast::<MachMsgPortDescriptor>(),
            d1,
        );
        std::ptr::write_unaligned(
            buf.as_mut_ptr()
                .add(hdr_sz + body_sz + desc_sz)
                .cast::<MachMsgPortDescriptor>(),
            d2,
        );
    }
    assert_eq!(collect_complex_msg_ports(&buf), vec![101, 202]);
}
