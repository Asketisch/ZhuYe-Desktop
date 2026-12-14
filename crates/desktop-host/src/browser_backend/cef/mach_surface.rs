//! macOS 零拷贝 `IOSurface` 宿主接收线程：直收 CEF Sidecar 经 Mach IPC 传来的帧句柄并零拷贝投递至 GPUI。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;

use parking_lot::Mutex;
use zhuye_browser_ipc::BrowserTabId;
use zhuye_browser_ipc::mach_surface::{MachRecvEvent, MachSurfaceServer, deallocate_mach_port};

use crate::HostPlatformSink;
use crate::domain::browser::frame::{BrowserFramePayload, OwnedMachPort};

static NEXT_SERVICE_SEQ: AtomicU64 = AtomicU64::new(1);

/// 宿主侧 macOS `IOSurface` Mach 接收服务封装（与 `SidecarInner` 同生命周期）。
pub(in crate::browser_backend) struct MachSurfaceRx {
    server: Arc<MachSurfaceServer>,
    expected_pid: Arc<AtomicU32>,
    tab_slots: Arc<Mutex<HashMap<u32, BrowserTabId>>>,
    next_slot: AtomicU32,
    thread: Option<JoinHandle<()>>,
}

impl MachSurfaceRx {
    /// 初始化用户会话级 Mach Bootstrap 服务并启动专用零拷贝帧接收线程。
    ///
    /// 若受限环境禁止 `bootstrap_check_in` 或显式配置 `ZHUYE_BROWSER_FORCE_SHM=1`，
    /// 返回 `None` 并由宿主无缝使用共享内存三缓冲通道。
    pub(in crate::browser_backend) fn start(sink: Arc<dyn HostPlatformSink>) -> Option<Self> {
        if std::env::var("ZHUYE_BROWSER_FORCE_SHM").as_deref() == Ok("1") {
            return None;
        }
        let seq = NEXT_SERVICE_SEQ.fetch_add(1, Ordering::Relaxed);
        let service_name = format!(
            "com.asketisch.zhuyedesktop.surf.{}.{seq}",
            std::process::id()
        );
        let u = uuid::Uuid::new_v4();
        let b = u.as_bytes();
        let cookie = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
            ^ u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);

        let server = match MachSurfaceServer::bind(service_name, cookie) {
            Ok(srv) => Arc::new(srv),
            Err(err) => {
                tracing::debug!(%err, "Mach IOSurface 服务初始化失败，将使用 SHM 通道");
                return None;
            }
        };
        let expected_pid = Arc::new(AtomicU32::new(0));
        let tab_slots: Arc<Mutex<HashMap<u32, BrowserTabId>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let srv_bg = Arc::clone(&server);
        let pid_bg = Arc::clone(&expected_pid);
        let tabs_bg = Arc::clone(&tab_slots);
        let handle = std::thread::Builder::new()
            .name("zhuye-cef-mach-rx".into())
            .spawn(move || {
                loop {
                    let frame = match srv_bg.recv_frame(pid_bg.load(Ordering::Acquire)) {
                        MachRecvEvent::Frame(frame) => frame,
                        MachRecvEvent::Rejected => continue,
                        MachRecvEvent::Closed => break,
                    };
                    let tab_id = tabs_bg.lock().get(&frame.tab_slot).cloned();
                    if let Some(tab_id) = tab_id {
                        sink.emit_browser_frame_v2(BrowserFramePayload::MacIoSurface {
                            tab_id,
                            mach_port: OwnedMachPort::new(frame.mach_port),
                            width: frame.width,
                            height: frame.height,
                            scale_factor: frame.scale_factor,
                        });
                    } else {
                        deallocate_mach_port(frame.mach_port);
                    }
                }
            })
            .ok();

        if handle.is_none() {
            server.close();
            return None;
        }
        Some(Self {
            server,
            expected_pid,
            tab_slots,
            next_slot: AtomicU32::new(1),
            thread: handle,
        })
    }

    pub(in crate::browser_backend) fn service_name(&self) -> &str {
        self.server.service_name()
    }

    pub(in crate::browser_backend) fn cookie_hex(&self) -> String {
        format!("{:016x}", self.server.cookie())
    }

    pub(in crate::browser_backend) fn set_expected_pid(&self, pid: u32) {
        self.expected_pid.store(pid, Ordering::Release);
    }

    pub(in crate::browser_backend) fn alloc_tab_slot(&self, tab_id: &BrowserTabId) -> u32 {
        let mut guard = self.tab_slots.lock();
        if let Some((&existing, _)) = guard.iter().find(|(_, id)| *id == tab_id) {
            return existing;
        }
        let slot = self.next_slot.fetch_add(1, Ordering::Relaxed).max(1);
        guard.insert(slot, tab_id.clone());
        slot
    }

    pub(in crate::browser_backend) fn remove_tab(&self, tab_id: &BrowserTabId) {
        self.tab_slots.lock().retain(|_, id| id != tab_id);
    }
}

impl Drop for MachSurfaceRx {
    fn drop(&mut self) {
        self.server.close();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
