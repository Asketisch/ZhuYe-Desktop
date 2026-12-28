//! macOS 跨进程零拷贝 `IOSurface` Mach Port 传递通道（`bootstrap_check_in` + `audit_token` 鉴权）。
//!
//! 解决本地 TCP IPC 无法携带内核 Mach Send Right 的问题：
//! - 宿主（`desktop-host`）在用户会合命名空间签入唯一接收端口，并发起 `MACH_RCV_TRAILER_AUDIT` 接收线程；
//! - 子进程（`zhuye-browser-host`）查找该服务端口，将 GPU `IOSurface` 封装为 Mach Send Right
//!   随尺寸与序列号元数据一并发送（`MACH_MSG_TYPE_MOVE_SEND`），零 TCP JSON 开销；
//! - 接收端同时校验内核 `audit_token` 中的发送方 PID 与随机 64-bit `cookie`，防止本地无关进程注入或伪造句柄。

#[path = "mach_surface_sys.rs"]
mod sys;

use std::ffi::{CString, c_uint};
use std::mem::size_of;
use std::sync::Mutex;

use sys::{
    DrainOutcome, KERN_SUCCESS, MACH_MSG_PORT_DESCRIPTOR, MACH_MSG_TYPE_COPY_SEND,
    MACH_MSG_TYPE_MOVE_SEND, MACH_MSGH_BITS_COMPLEX, MACH_RCV_LARGE, MACH_RCV_MSG,
    MACH_RCV_TOO_LARGE, MACH_RCV_TRAILER_AUDIT, MACH_SEND_MSG, MACH_SEND_TIMEOUT,
    MachMsgAuditTrailer, MachMsgBody, MachMsgHeader, MachMsgPortDescriptor, SEND_TIMEOUT_MS,
    SurfRecvMsg, SurfSendMsg, TASK_BOOTSTRAP_PORT, bootstrap_check_in, bootstrap_look_up,
    constant_time_u64_eq, destroy_receive_port, destroy_received_msg_descriptors,
    drain_oversized_message, mach_msg, mach_port_deallocate, mach_task_self_, sanitize_scale,
    send_wake_message, task_get_special_port,
};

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
    /// 接收端口已关闭或遭遇不可恢复排空错误，接收循环应立即退出。
    Closed,
}

struct PortState {
    port: c_uint,
    closed: bool,
    in_flight: usize,
}

struct InFlightGuard<'a> {
    state: &'a Mutex<PortState>,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        let port_to_destroy = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.in_flight = guard.in_flight.saturating_sub(1);
            if guard.in_flight == 0 && guard.closed && guard.port != 0 {
                std::mem::replace(&mut guard.port, 0)
            } else {
                0
            }
        };
        if port_to_destroy != 0 {
            destroy_receive_port(port_to_destroy);
        }
    }
}

/// 宿主侧 Mach `IOSurface` 帧接收服务端。
pub struct MachSurfaceServer {
    state: Mutex<PortState>,
    service_name: String,
    cookie: u64,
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
            state: Mutex::new(PortState {
                port: recv_port,
                closed: false,
                in_flight: 0,
            }),
            service_name,
            cookie,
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

    fn acquire_active_port(&self) -> Option<(c_uint, InFlightGuard<'_>)> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.closed || guard.port == 0 {
            return None;
        }
        guard.in_flight += 1;
        let port = guard.port;
        drop(guard);
        Some((port, InFlightGuard { state: &self.state }))
    }

    fn is_closed(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).closed
    }

    /// 阻塞接收下一帧 `IOSurface` Mach Port，并强制校验发送方 PID 与口令。
    pub fn recv_frame(&self, expected_pid: u32) -> MachRecvEvent {
        // 修复原因/依据：通过互斥锁与 in_flight 引用计数守卫端口生命周期，消除 close() 并发销毁导致的端口名复用 TOCTOU。
        let Some((recv_port, _guard)) = self.acquire_active_port() else {
            return MachRecvEvent::Closed;
        };
        let mut raw = [0u64; size_of::<SurfRecvMsg>().div_ceil(8)];
        let buf_bytes = raw.len() * 8;
        let kr = unsafe {
            mach_msg(
                raw.as_mut_ptr().cast::<MachMsgHeader>(),
                MACH_RCV_MSG | MACH_RCV_LARGE | MACH_RCV_TRAILER_AUDIT,
                0,
                size_of::<SurfRecvMsg>() as u32,
                recv_port,
                0,
                0,
            )
        };
        if kr == MACH_RCV_TOO_LARGE {
            if self.is_closed() {
                return MachRecvEvent::Closed;
            }
            let reported =
                unsafe { std::ptr::read_unaligned(raw.as_ptr().cast::<MachMsgHeader>()).msgh_size };
            // 修复原因/依据：超长消息若超出硬上限或反复报 MACH_RCV_TOO_LARGE，必须关闭端口并上报 Closed，防接收线程死循环。
            return match drain_oversized_message(recv_port, reported) {
                DrainOutcome::Drained => MachRecvEvent::Rejected,
                DrainOutcome::Fatal => {
                    self.mark_closed_and_wake_others();
                    MachRecvEvent::Closed
                }
            };
        }
        if kr != KERN_SUCCESS {
            return MachRecvEvent::Closed;
        }
        if self.is_closed() {
            destroy_received_msg_descriptors(raw.as_mut_ptr().cast::<u8>(), buf_bytes);
            return MachRecvEvent::Closed;
        }
        let msg = unsafe { std::ptr::read_unaligned(raw.as_ptr().cast::<SurfRecvMsg>()) };
        let has_single_port = (msg.header.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0
            && msg.body.msgh_descriptor_count == 1
            && msg.desc.type_ == MACH_MSG_PORT_DESCRIPTOR
            && msg.desc.name != 0;
        let valid_trailer =
            msg.trailer.msgh_trailer_size >= size_of::<MachMsgAuditTrailer>() as u32;
        let sender_pid = msg.trailer.msgh_audit[5];
        let valid_sender = valid_trailer && expected_pid != 0 && sender_pid == expected_pid;
        let valid_cookie = constant_time_u64_eq(msg.cookie, self.cookie);

        // 修复原因/依据：要求 msgh_size 严格等于 SurfSendMsg 并校验审计尾标长度，防止伪造截断或附加字段消息绕过校验。
        if !has_single_port
            || msg.header.msgh_size != size_of::<SurfSendMsg>() as u32
            || !valid_sender
            || !valid_cookie
        {
            // 修复原因/依据：拒绝分支调用 mach_msg_destroy 释放全部端口、OOL 与 OOL-ports 描述符，防止内核资源泄漏。
            destroy_received_msg_descriptors(raw.as_mut_ptr().cast::<u8>(), buf_bytes);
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

    fn mark_closed_and_wake_others(&self) {
        let (port, wake_count, _guard) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            if guard.port != 0 && guard.in_flight > 1 {
                let others = guard.in_flight - 1;
                guard.in_flight += 1;
                (
                    guard.port,
                    others,
                    Some(InFlightGuard { state: &self.state }),
                )
            } else {
                (0, 0, None)
            }
        };
        if port != 0 {
            for _ in 0..wake_count {
                send_wake_message(port);
            }
        }
    }

    /// 显式关闭接收端口：无在途调用时立即销毁，存在阻塞接收时持引用计数投递唤醒消息，由最后退出者安全销毁。
    pub fn close(&self) {
        let (destroy_now, wake_port, wake_count, _guard) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            if guard.port == 0 {
                (0, 0, 0, None)
            } else if guard.in_flight == 0 {
                (std::mem::replace(&mut guard.port, 0), 0, 0, None)
            } else {
                let waiters = guard.in_flight;
                guard.in_flight += 1;
                (
                    0,
                    guard.port,
                    waiters,
                    Some(InFlightGuard { state: &self.state }),
                )
            }
        };
        if destroy_now != 0 {
            destroy_receive_port(destroy_now);
        } else if wake_port != 0 {
            for _ in 0..wake_count {
                send_wake_message(wake_port);
            }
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

#[cfg(test)]
#[path = "mach_surface_tests.rs"]
mod tests;
