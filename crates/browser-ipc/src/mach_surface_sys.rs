//! macOS Mach IPC 底层 FFI 声明、线格式结构体、端口回收与超长消息排空辅助。

use std::ffi::{c_char, c_int, c_uint};
use std::mem::size_of;

pub(super) const MACH_SEND_MSG: u32 = 0x0000_0001;
pub(super) const MACH_RCV_MSG: u32 = 0x0000_0002;
pub(super) const MACH_RCV_LARGE: u32 = 0x0000_0004;
pub(super) const MACH_SEND_TIMEOUT: u32 = 0x0000_0010;
pub(super) const MACH_RCV_TIMEOUT: u32 = 0x0000_0100;
pub(super) const MACH_RCV_TRAILER_AUDIT: u32 = 0x0300_0000;
pub(super) const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
pub(super) const MACH_MSG_TYPE_MOVE_SEND: u8 = 17;
pub(super) const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
pub(super) const MACH_MSG_TYPE_MAKE_SEND: u32 = 20;
pub(super) const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
pub(super) const MACH_PORT_RIGHT_RECEIVE: u32 = 1;
pub(super) const TASK_BOOTSTRAP_PORT: c_int = 4;
pub(super) const KERN_SUCCESS: c_int = 0;
pub(super) const MACH_RCV_TIMED_OUT: c_int = 0x1000_4003;
pub(super) const MACH_RCV_TOO_LARGE: c_int = 0x1000_4004;
pub(super) const SEND_TIMEOUT_MS: u32 = 100;
/// 排空畸形/超长消息时的硬上限（1 MiB），超出即认定对端异常并关闭端口防止内存耗尽与死循环。
pub(super) const MAX_DRAIN_BYTES: usize = 1024 * 1024;
/// 单次超长消息排空最多扩容重试次数。
const MAX_DRAIN_RETRIES: usize = 4;
/// 显式关闭端口时投递的进程内唤醒消息 ID。
pub(super) const WAKE_MSG_ID: c_int = 0x5A59_574B;

unsafe extern "C" {
    pub(super) static mach_task_self_: c_uint;
    pub(super) fn task_get_special_port(
        task: c_uint,
        which_port: c_int,
        special_port: *mut c_uint,
    ) -> c_int;
    pub(super) fn bootstrap_check_in(
        bp: c_uint,
        service_name: *const c_char,
        sp: *mut c_uint,
    ) -> c_int;
    pub(super) fn bootstrap_look_up(
        bp: c_uint,
        service_name: *const c_char,
        sp: *mut c_uint,
    ) -> c_int;
    pub(super) fn mach_port_deallocate(task: c_uint, name: c_uint) -> c_int;
    pub(super) fn mach_port_mod_refs(task: c_uint, name: c_uint, right: u32, delta: c_int)
    -> c_int;
    pub(super) fn mach_msg(
        msg: *mut MachMsgHeader,
        option: u32,
        send_size: u32,
        rcv_size: u32,
        rcv_name: c_uint,
        timeout: u32,
        notify: c_uint,
    ) -> c_int;
    pub(super) fn mach_msg_destroy(msg: *mut MachMsgHeader);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MachMsgHeader {
    pub(super) msgh_bits: u32,
    pub(super) msgh_size: u32,
    pub(super) msgh_remote_port: c_uint,
    pub(super) msgh_local_port: c_uint,
    pub(super) msgh_voucher_port: c_uint,
    pub(super) msgh_id: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MachMsgBody {
    pub(super) msgh_descriptor_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MachMsgPortDescriptor {
    pub(super) name: c_uint,
    pub(super) pad1: u32,
    pub(super) pad2: u16,
    pub(super) disposition: u8,
    pub(super) type_: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MachMsgAuditTrailer {
    pub(super) msgh_trailer_type: u32,
    pub(super) msgh_trailer_size: u32,
    pub(super) msgh_seqno: u32,
    pub(super) msgh_sender: [u32; 2],
    pub(super) msgh_audit: [u32; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct SurfSendMsg {
    pub(super) header: MachMsgHeader,
    pub(super) body: MachMsgBody,
    pub(super) desc: MachMsgPortDescriptor,
    pub(super) seq: u64,
    pub(super) cookie: u64,
    pub(super) tab_slot: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) scale_bits: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct SurfRecvMsg {
    pub(super) header: MachMsgHeader,
    pub(super) body: MachMsgBody,
    pub(super) desc: MachMsgPortDescriptor,
    pub(super) seq: u64,
    pub(super) cookie: u64,
    pub(super) tab_slot: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) scale_bits: u32,
    pub(super) trailer: MachMsgAuditTrailer,
}

const _: () = assert!(size_of::<MachMsgHeader>() == 24);
const _: () = assert!(size_of::<MachMsgBody>() == 4);
const _: () = assert!(size_of::<MachMsgPortDescriptor>() == 12);
const _: () = assert!(size_of::<MachMsgAuditTrailer>() == 52);
const _: () = assert!(size_of::<SurfSendMsg>() == 72);
const _: () = assert!(size_of::<SurfRecvMsg>() == 128);

/// 排空超长消息的结果。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DrainOutcome {
    /// 已排空或队列已空，可继续接收。
    Drained,
    /// 超出排空硬上限或遇到不可恢复错误，调用方应关闭端口并结束接收循环。
    Fatal,
}

/// 解析复杂 Mach 消息字节流并钳制边界后，返回所有待释放的端口 Send Right 名称。
pub(super) fn collect_complex_msg_ports(buf: &[u8]) -> Vec<c_uint> {
    let base_off = size_of::<MachMsgHeader>() + size_of::<MachMsgBody>();
    if buf.len() < base_off {
        return Vec::new();
    }
    let ptr = buf.as_ptr();
    let hdr = unsafe { std::ptr::read_unaligned(ptr.cast::<MachMsgHeader>()) };
    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) == 0 {
        return Vec::new();
    }
    let body = unsafe {
        std::ptr::read_unaligned(ptr.add(size_of::<MachMsgHeader>()).cast::<MachMsgBody>())
    };
    let msg_end = buf.len().min(hdr.msgh_size as usize);
    if msg_end <= base_off {
        return Vec::new();
    }
    let max_desc = (msg_end - base_off) / size_of::<MachMsgPortDescriptor>();
    let count = (body.msgh_descriptor_count as usize).min(max_desc);
    let mut ports = Vec::with_capacity(count);
    for idx in 0..count {
        let off = base_off + idx * size_of::<MachMsgPortDescriptor>();
        let desc =
            unsafe { std::ptr::read_unaligned(ptr.add(off).cast::<MachMsgPortDescriptor>()) };
        if desc.type_ == MACH_MSG_PORT_DESCRIPTOR && desc.name != 0 {
            ports.push(desc.name);
        }
    }
    ports
}

/// 释放复杂 Mach 消息内携带的全部端口 Send Right，避免拒绝分支或排空分支泄漏内核句柄。
pub(super) fn release_complex_msg_ports(buf: &[u8]) {
    for port in collect_complex_msg_ports(buf) {
        let _ = unsafe { mach_port_deallocate(mach_task_self_, port) };
    }
}

/// 释放复杂 Mach 消息内携带的全部内核描述符（含端口、OOL 内存与 OOL 端口数组），防止拒绝或排空分支泄漏。
pub(super) fn destroy_received_msg_descriptors(buf: *mut u8, buf_len: usize) {
    if buf.is_null() || buf_len < size_of::<MachMsgHeader>() {
        return;
    }
    let hdr = unsafe { std::ptr::read_unaligned(buf.cast::<MachMsgHeader>()) };
    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 && (hdr.msgh_size as usize) <= buf_len {
        unsafe { mach_msg_destroy(buf.cast::<MachMsgHeader>()) };
    }
}

/// 按上报尺寸计算下一次排空缓冲大小；若上报尺寸超出硬上限则返回 `None`。
pub(super) fn compute_drain_len(reported_size: u32, current_len: usize) -> Option<usize> {
    let needed = (reported_size as usize).saturating_add(128);
    if needed > MAX_DRAIN_BYTES {
        return None;
    }
    let target = needed
        .max(size_of::<SurfRecvMsg>())
        .max(current_len.saturating_mul(2))
        .min(MAX_DRAIN_BYTES);
    Some(target)
}

/// 非阻塞排空滞留在接收队列头部的超长消息并释放其中全部内核描述符。
/// 若连续遭遇 `MACH_RCV_TOO_LARGE` 且超出上限或重试耗尽，则返回 [`DrainOutcome::Fatal`]。
pub(super) fn drain_oversized_message(recv_port: c_uint, initial_size: u32) -> DrainOutcome {
    let Some(mut drain_len) = compute_drain_len(initial_size, 0) else {
        return DrainOutcome::Fatal;
    };
    for _ in 0..MAX_DRAIN_RETRIES {
        let mut discard = vec![0u64; drain_len.div_ceil(8)];
        let byte_len = discard.len() * 8;
        let kr = unsafe {
            mach_msg(
                discard.as_mut_ptr().cast::<MachMsgHeader>(),
                MACH_RCV_MSG | MACH_RCV_LARGE | MACH_RCV_TIMEOUT,
                0,
                byte_len as u32,
                recv_port,
                0,
                0,
            )
        };
        if kr == KERN_SUCCESS {
            destroy_received_msg_descriptors(discard.as_mut_ptr().cast::<u8>(), byte_len);
            return DrainOutcome::Drained;
        }
        if kr == MACH_RCV_TIMED_OUT {
            return DrainOutcome::Drained;
        }
        if kr == MACH_RCV_TOO_LARGE {
            let next_reported = unsafe {
                std::ptr::read_unaligned(discard.as_ptr().cast::<MachMsgHeader>()).msgh_size
            };
            // 若已达 MAX_DRAIN_BYTES 或上报尺寸超过硬上限，立即终止接收避免死循环。
            if drain_len >= MAX_DRAIN_BYTES {
                return DrainOutcome::Fatal;
            }
            let Some(next_len) = compute_drain_len(next_reported, drain_len) else {
                return DrainOutcome::Fatal;
            };
            drain_len = next_len;
            continue;
        }
        return DrainOutcome::Fatal;
    }
    DrainOutcome::Fatal
}

/// 向接收端口自身投递一条非阻塞空唤醒消息（通过 `MAKE_SEND` 免预留额外 send right）。
pub(super) fn send_wake_message(recv_port: c_uint) {
    let mut wake = MachMsgHeader {
        msgh_bits: MACH_MSG_TYPE_MAKE_SEND,
        msgh_size: size_of::<MachMsgHeader>() as u32,
        msgh_remote_port: recv_port,
        msgh_local_port: 0,
        msgh_voucher_port: 0,
        msgh_id: WAKE_MSG_ID,
    };
    let _ = unsafe {
        mach_msg(
            &mut wake,
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            size_of::<MachMsgHeader>() as u32,
            0,
            0,
            0,
            0,
        )
    };
}

/// 释放接收端 Receive Right。
pub(super) fn destroy_receive_port(port: c_uint) {
    if port != 0 {
        let _ = unsafe { mach_port_mod_refs(mach_task_self_, port, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

pub(super) fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

pub(super) fn constant_time_u64_eq(a: u64, b: u64) -> bool {
    let diff = a ^ b;
    let fold = (diff | diff.wrapping_neg()) >> 63;
    fold == 0
}
