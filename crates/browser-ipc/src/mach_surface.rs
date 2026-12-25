//! macOS 跨进程零拷贝 `IOSurface` Mach Port 传递通道（`bootstrap_check_in` + `audit_token` 鉴权）。
//!
//! 解决本地 TCP IPC 无法携带内核 Mach Send Right 的问题：
//! - 宿主（`desktop-host`）在用户会合命名空间签入唯一接收端口，并发起 `MACH_RCV_TRAILER_AUDIT` 接收线程；
//! - 子进程（`zhuye-browser-host`）查找该服务端口，将 GPU `IOSurface` 封装为 Mach Send Right
//!   随尺寸与序列号元数据一并发送（`MACH_MSG_TYPE_MOVE_SEND`），零 TCP JSON 开销；
//! - 接收端同时校验内核 `audit_token` 中的发送方 PID 与随机 64-bit `cookie`，防止本地无关进程注入或伪造句柄。

use std::ffi::{CString, c_char, c_int, c_uint};
use std::mem::{MaybeUninit, size_of};
use std::sync::atomic::{AtomicBool, Ordering};

const MACH_SEND_MSG: u32 = 0x0000_0001;
const MACH_RCV_MSG: u32 = 0x0000_0002;
const MACH_RCV_LARGE: u32 = 0x0000_0004;
const MACH_SEND_TIMEOUT: u32 = 0x0000_0010;
const MACH_RCV_TIMEOUT: u32 = 0x0000_0100;
const MACH_RCV_TRAILER_AUDIT: u32 = 0x0300_0000;
const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
const MACH_MSG_TYPE_MOVE_SEND: u8 = 17;
const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
const MACH_PORT_RIGHT_RECEIVE: u32 = 1;
const MACH_PORT_RIGHT_SEND: u32 = 0;
const TASK_BOOTSTRAP_PORT: c_int = 4;
const KERN_SUCCESS: c_int = 0;
const MACH_RCV_TOO_LARGE: c_int = 0x1000_4004;
const SEND_TIMEOUT_MS: u32 = 100;

unsafe extern "C" {
    static mach_task_self_: c_uint;
    fn task_get_special_port(task: c_uint, which_port: c_int, special_port: *mut c_uint) -> c_int;
    fn bootstrap_check_in(bp: c_uint, service_name: *const c_char, sp: *mut c_uint) -> c_int;
    fn bootstrap_look_up(bp: c_uint, service_name: *const c_char, sp: *mut c_uint) -> c_int;
    fn mach_port_deallocate(task: c_uint, name: c_uint) -> c_int;
    fn mach_port_mod_refs(task: c_uint, name: c_uint, right: u32, delta: c_int) -> c_int;
    fn mach_msg(
        msg: *mut MachMsgHeader,
        option: u32,
        send_size: u32,
        rcv_size: u32,
        rcv_name: c_uint,
        timeout: u32,
        notify: c_uint,
    ) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MachMsgHeader {
    msgh_bits: u32,
    msgh_size: u32,
    msgh_remote_port: c_uint,
    msgh_local_port: c_uint,
    msgh_voucher_port: c_uint,
    msgh_id: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MachMsgBody {
    msgh_descriptor_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MachMsgPortDescriptor {
    name: c_uint,
    pad1: u32,
    pad2: u16,
    disposition: u8,
    type_: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MachMsgAuditTrailer {
    msgh_trailer_type: u32,
    msgh_trailer_size: u32,
    msgh_seqno: u32,
    msgh_sender: [u32; 2],
    msgh_audit: [u32; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SurfSendMsg {
    header: MachMsgHeader,
    body: MachMsgBody,
    desc: MachMsgPortDescriptor,
    seq: u64,
    cookie: u64,
    tab_slot: u32,
    width: u32,
    height: u32,
    scale_bits: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SurfRecvMsg {
    header: MachMsgHeader,
    body: MachMsgBody,
    desc: MachMsgPortDescriptor,
    seq: u64,
    cookie: u64,
    tab_slot: u32,
    width: u32,
    height: u32,
    scale_bits: u32,
    trailer: MachMsgAuditTrailer,
}

const _: () = assert!(size_of::<MachMsgHeader>() == 24);
const _: () = assert!(size_of::<MachMsgBody>() == 4);
const _: () = assert!(size_of::<MachMsgPortDescriptor>() == 12);
const _: () = assert!(size_of::<MachMsgAuditTrailer>() == 52);
const _: () = assert!(size_of::<SurfSendMsg>() == 72);
const _: () = assert!(size_of::<SurfRecvMsg>() == 128);

/// 通过 Mach IPC 零拷贝收到的单帧元数据与 Mach Send Right 句柄。
#[derive(Debug)]
pub struct ReceivedMachSurfaceFrame {
    /// 目标标签页数值槽位。
    pub tab_slot: u32,
    /// 调用方必须接管并在提取 `IOSurface` 后释放的 Mach Send Right。
    pub mach_port: u32,
    /// 帧物理像素宽度。
    pub width: u32,
    /// 帧物理像素高度。
    pub height: u32,
    /// 显示器缩放倍率。
    pub scale_factor: f32,
    /// 单调递增帧序列号。
    pub seq: u64,
}

/// [`MachSurfaceServer::recv_frame`] 阻塞接收结果。
#[derive(Debug)]
pub enum MachRecvEvent {
    /// 收到校验通过的 `IOSurface` 帧。
    Frame(ReceivedMachSurfaceFrame),
    /// 收到未通过 PID 或口令校验的消息（句柄已回收）。
    Rejected,
    /// 接收端口已关闭，接收循环应立即退出。
    Closed,
}

/// 宿主侧 Mach `IOSurface` 帧接收服务端。
pub struct MachSurfaceServer {
    recv_port: c_uint,
    service_name: String,
    cookie: u64,
    closed: AtomicBool,
}

impl MachSurfaceServer {
    /// 向当前用户 Mach Bootstrap 命名空间签入唯一接收服务。
    pub fn bind(service_name: impl Into<String>, cookie: u64) -> Result<Self, String> {
        let service_name = service_name.into();
        let c_name =
            CString::new(service_name.as_str()).map_err(|_| "Mach 服务名含空字符".to_string())?;
        let mut bp: c_uint = 0;
        let kr_bp = unsafe { task_get_special_port(mach_task_self_, TASK_BOOTSTRAP_PORT, &mut bp) };
        if kr_bp != KERN_SUCCESS || bp == 0 {
            return Err(format!("获取 TASK_BOOTSTRAP_PORT 失败: kr={kr_bp}"));
        }
        let mut recv_port: c_uint = 0;
        let kr = unsafe { bootstrap_check_in(bp, c_name.as_ptr(), &mut recv_port) };
        let _ = unsafe { mach_port_deallocate(mach_task_self_, bp) };
        if kr != KERN_SUCCESS || recv_port == 0 {
            return Err(format!("bootstrap_check_in({service_name}) 失败: kr={kr}"));
        }
        Ok(Self {
            recv_port,
            service_name,
            cookie,
            closed: AtomicBool::new(false),
        })
    }

    /// 返回注册在用户会合域的服务名（供子进程 lookup）。
    pub fn service_name(&self) -> &str {
        &self.service_name
    }

    /// 返回会话 64-bit 随机校验口令。
    pub fn cookie(&self) -> u64 {
        self.cookie
    }

    /// 阻塞接收下一帧 `IOSurface` Mach Port，并强制校验发送方 PID 与口令。
    pub fn recv_frame(&self, expected_pid: u32) -> MachRecvEvent {
        if self.closed.load(Ordering::Acquire) {
            return MachRecvEvent::Closed;
        }
        let mut raw = MaybeUninit::<SurfRecvMsg>::zeroed();
        let msg_ptr = raw.as_mut_ptr();
        let kr = unsafe {
            mach_msg(
                msg_ptr.cast::<MachMsgHeader>(),
                MACH_RCV_MSG | MACH_RCV_LARGE | MACH_RCV_TRAILER_AUDIT,
                0,
                size_of::<SurfRecvMsg>() as u32,
                self.recv_port,
                0,
                0,
            )
        };
        if kr == MACH_RCV_TOO_LARGE {
            // 修复原因/依据：超长消息会被内核留在端口队列中，需非阻塞排空并回收其中的 Send Right，避免接收线程退出或死循环。
            self.drain_oversized_message(unsafe { raw.assume_init_ref().header.msgh_size });
            return MachRecvEvent::Rejected;
        }
        if kr != KERN_SUCCESS {
            return MachRecvEvent::Closed;
        }
        let msg = unsafe { raw.assume_init() };
        let has_port = (msg.header.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0
            && msg.body.msgh_descriptor_count == 1
            && msg.desc.type_ == MACH_MSG_PORT_DESCRIPTOR
            && msg.desc.name != 0;
        let sender_pid = msg.trailer.msgh_audit[5];
        let valid_sender = expected_pid != 0 && sender_pid == expected_pid;
        let valid_cookie = constant_time_u64_eq(msg.cookie, self.cookie);

        if !has_port
            || msg.header.msgh_size < size_of::<SurfSendMsg>() as u32
            || !valid_sender
            || !valid_cookie
        {
            if has_port {
                let _ = unsafe { mach_port_deallocate(mach_task_self_, msg.desc.name) };
            }
            return MachRecvEvent::Rejected;
        }

        let scale_factor = sanitize_scale(f32::from_bits(msg.scale_bits));
        MachRecvEvent::Frame(ReceivedMachSurfaceFrame {
            tab_slot: msg.tab_slot,
            mach_port: msg.desc.name,
            width: msg.width,
            height: msg.height,
            scale_factor,
            seq: msg.seq,
        })
    }

    fn drain_oversized_message(&self, reported_size: u32) {
        let drain_len = (reported_size as usize)
            .saturating_add(128)
            .clamp(size_of::<SurfRecvMsg>(), 64 * 1024);
        let mut discard = vec![0u64; drain_len.div_ceil(8)];
        let byte_len = discard.len() * 8;
        let kr = unsafe {
            mach_msg(
                discard.as_mut_ptr().cast::<MachMsgHeader>(),
                MACH_RCV_MSG | MACH_RCV_LARGE | MACH_RCV_TIMEOUT,
                0,
                byte_len as u32,
                self.recv_port,
                0,
                0,
            )
        };
        if kr != KERN_SUCCESS {
            return;
        }
        let bytes = discard.as_ptr().cast::<u8>();
        let hdr = unsafe { std::ptr::read_unaligned(bytes.cast::<MachMsgHeader>()) };
        let base_off = size_of::<MachMsgHeader>() + size_of::<MachMsgBody>();
        if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 && byte_len >= base_off {
            let body = unsafe {
                std::ptr::read_unaligned(
                    bytes.add(size_of::<MachMsgHeader>()).cast::<MachMsgBody>(),
                )
            };
            let max_desc = (byte_len - base_off) / size_of::<MachMsgPortDescriptor>();
            for idx in 0..(body.msgh_descriptor_count as usize).min(max_desc) {
                let off = base_off + idx * size_of::<MachMsgPortDescriptor>();
                let desc = unsafe {
                    std::ptr::read_unaligned(bytes.add(off).cast::<MachMsgPortDescriptor>())
                };
                if desc.type_ == MACH_MSG_PORT_DESCRIPTOR && desc.name != 0 {
                    let _ = unsafe { mach_port_deallocate(mach_task_self_, desc.name) };
                }
            }
        }
    }

    /// 显式关闭并销毁接收端口（立即唤醒阻塞中的 `recv_frame` 退出循环）。
    pub fn close(&self) {
        if !self.closed.swap(true, Ordering::AcqRel) && self.recv_port != 0 {
            let _ = unsafe {
                mach_port_mod_refs(mach_task_self_, self.recv_port, MACH_PORT_RIGHT_RECEIVE, -1)
            };
        }
    }
}

impl Drop for MachSurfaceServer {
    fn drop(&mut self) {
        self.close();
    }
}

/// Sidecar 子进程侧 Mach `IOSurface` 发送端。
pub struct MachSurfaceSender {
    remote_port: c_uint,
    cookie: u64,
}

impl MachSurfaceSender {
    /// 查找宿主已签入的 Mach 服务并建立发送通道。
    pub fn connect(service_name: &str, cookie: u64) -> Result<Self, String> {
        let c_name = CString::new(service_name).map_err(|_| "Mach 服务名含空字符".to_string())?;
        let mut bp: c_uint = 0;
        let kr_bp = unsafe { task_get_special_port(mach_task_self_, TASK_BOOTSTRAP_PORT, &mut bp) };
        if kr_bp != KERN_SUCCESS || bp == 0 {
            return Err(format!("获取 TASK_BOOTSTRAP_PORT 失败: kr={kr_bp}"));
        }
        let mut remote_port: c_uint = 0;
        let kr = unsafe { bootstrap_look_up(bp, c_name.as_ptr(), &mut remote_port) };
        let _ = unsafe { mach_port_deallocate(mach_task_self_, bp) };
        if kr != KERN_SUCCESS || remote_port == 0 {
            return Err(format!("bootstrap_look_up({service_name}) 失败: kr={kr}"));
        }
        Ok(Self {
            remote_port,
            cookie,
        })
    }

    /// 零拷贝发送由 `IOSurfaceCreateMachPort` 产出的 Send Right；发送失败时立即释放该端口避免泄漏。
    pub fn send_surface_port(
        &self,
        tab_slot: u32,
        surface_mach_port: u32,
        width: u32,
        height: u32,
        scale_factor: f32,
        seq: u64,
    ) -> Result<(), String> {
        if surface_mach_port == 0 {
            return Err("无效的 IOSurface Mach Port".to_string());
        }
        let mut msg = SurfSendMsg {
            header: MachMsgHeader {
                msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                msgh_size: size_of::<SurfSendMsg>() as u32,
                msgh_remote_port: self.remote_port,
                msgh_local_port: 0,
                msgh_voucher_port: 0,
                msgh_id: 1,
            },
            body: MachMsgBody {
                msgh_descriptor_count: 1,
            },
            desc: MachMsgPortDescriptor {
                name: surface_mach_port,
                pad1: 0,
                pad2: 0,
                disposition: MACH_MSG_TYPE_MOVE_SEND,
                type_: MACH_MSG_PORT_DESCRIPTOR,
            },
            seq,
            cookie: self.cookie,
            tab_slot,
            width,
            height,
            scale_bits: sanitize_scale(scale_factor).to_bits(),
        };
        let kr = unsafe {
            mach_msg(
                (&mut msg as *mut SurfSendMsg).cast::<MachMsgHeader>(),
                MACH_SEND_MSG | MACH_SEND_TIMEOUT,
                size_of::<SurfSendMsg>() as u32,
                0,
                0,
                SEND_TIMEOUT_MS,
                0,
            )
        };
        if kr != KERN_SUCCESS {
            let _ = unsafe { mach_port_deallocate(mach_task_self_, surface_mach_port) };
            return Err(format!("mach_msg 发送 IOSurface 失败: kr={kr}"));
        }
        Ok(())
    }
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

impl Drop for MachSurfaceSender {
    fn drop(&mut self) {
        if self.remote_port != 0 {
            let _ = unsafe { mach_port_deallocate(mach_task_self_, self.remote_port) };
        }
    }
}

/// 释放单次接收到的 Send Right（测试或错误兜底使用）。
pub fn deallocate_mach_port(port: u32) {
    if port != 0 {
        let _ = unsafe { mach_port_deallocate(mach_task_self_, port) };
    }
}

/// 生成供同进程或跨进程 Mach 传输测试使用的伪 Send Right（仅测试用）。
#[cfg(test)]
fn alloc_dummy_send_port() -> c_uint {
    let mut port: c_uint = 0;
    let kr = unsafe {
        mach_port_allocate(mach_task_self_, MACH_PORT_RIGHT_RECEIVE, &mut port);
        mach_port_insert_right(mach_task_self_, port, port, 20) // MAKE_SEND
    };
    let _ = kr;
    port
}

#[cfg(test)]
unsafe extern "C" {
    fn mach_port_allocate(task: c_uint, right: u32, name: *mut c_uint) -> c_int;
    fn mach_port_insert_right(task: c_uint, name: c_uint, poly: c_uint, poly_poly: u32) -> c_int;
}

fn constant_time_u64_eq(a: u64, b: u64) -> bool {
    let diff = a ^ b;
    let fold = (diff | diff.wrapping_neg()) >> 63;
    let _ = MACH_PORT_RIGHT_SEND;
    fold == 0
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn mach_surface_channel_transfers_verifies_cookie_and_unblocks_on_close() {
        use super::{MachRecvEvent, MachSurfaceSender, MachSurfaceServer, deallocate_mach_port};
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
}
