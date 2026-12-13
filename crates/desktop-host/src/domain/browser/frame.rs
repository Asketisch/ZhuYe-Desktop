//! 零 Base64 浏览器实时像素帧载体定义。

use std::sync::Arc;

use zhuye_browser_ipc::BrowserTabId;

/// macOS `IOSurface` 跨进程 Mach Send Right 的 RAII 引用计数句柄，末次释放时自动 `mach_port_deallocate`。
#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
pub struct OwnedMachPort(Arc<MachPortGuard>);

#[cfg(target_os = "macos")]
#[derive(Debug)]
struct MachPortGuard(u32);

#[cfg(target_os = "macos")]
impl Drop for MachPortGuard {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe extern "C" {
                static mach_task_self_: u32;
                fn mach_port_deallocate(task: u32, name: u32) -> i32;
            }
            // Safety: `self.0` 为合法的 Mach send right，随最后一个引用释放核内句柄，杜绝内核端口泄漏。
            let _ = unsafe { mach_port_deallocate(mach_task_self_, self.0) };
        }
    }
}

#[cfg(target_os = "macos")]
impl OwnedMachPort {
    /// 接管一个跨进程收到的 Mach send right 句柄。
    pub fn new(port: u32) -> Self {
        Self(Arc::new(MachPortGuard(port)))
    }

    /// 返回底层裸 Mach port 编号（供 `IOSurfaceRef::lookup_from_mach_port` 使用）。
    pub fn raw(&self) -> u32 {
        self.0.0
    }
}

/// 宿主运行时投递给 UI 渲染器的最新浏览器像素帧载荷。
///
/// 彻底摆脱旧方案 Base64 字符串往返：
/// - CEF macOS 主路径直接传递 `IOSurface` 跨进程 Mach Port（GPUI 零拷贝包装为 `CVPixelBuffer`）；
/// - CEF 跨平台共享内存路径直接传递紧致 BGRA8 字节流；
/// - 外部 Chrome CDP screencast 降级路径先在后台线程解码 Base64 后传递纯 JPEG 二进制字节。
#[derive(Debug, Clone)]
pub enum BrowserFramePayload {
    /// macOS 跨进程 `IOSurface` Mach Send Port（零 CPU 拷贝，析构自动释放 Send Right）。
    #[cfg(target_os = "macos")]
    MacIoSurface {
        /// 来源标签页 ID。
        tab_id: BrowserTabId,
        /// RAII Mach send right 句柄。
        mach_port: OwnedMachPort,
        /// 物理像素宽度。
        width: u32,
        /// 物理像素高度。
        height: u32,
        /// 设备缩放比。
        scale_factor: f32,
    },
    /// 原始 BGRA8 像素帧（无需图像解码；`Arc<Vec<u8>>` 支持单写零拷贝 `Arc::try_unwrap` 移交所有权）。
    RawBgra {
        /// 来源标签页 ID。
        tab_id: BrowserTabId,
        /// 物理像素宽度。
        width: u32,
        /// 物理像素高度。
        height: u32,
        /// 设备缩放比。
        scale_factor: f32,
        /// BGRA8 像素数据。
        bytes: Arc<Vec<u8>>,
    },
    /// 压缩 JPEG 二进制字节（外置 Chrome CDP 降级路径）。
    EncodedJpeg {
        /// 来源标签页 ID。
        tab_id: BrowserTabId,
        /// 可选帧宽。
        width: Option<u32>,
        /// 可选帧高。
        height: Option<u32>,
        /// 原始 JPEG 字节流。
        bytes: Arc<[u8]>,
    },
}

impl BrowserFramePayload {
    /// 获取该帧所属的标签页 ID。
    pub fn tab_id(&self) -> &BrowserTabId {
        match self {
            #[cfg(target_os = "macos")]
            Self::MacIoSurface { tab_id, .. } => tab_id,
            Self::RawBgra { tab_id, .. } => tab_id,
            Self::EncodedJpeg { tab_id, .. } => tab_id,
        }
    }
}
