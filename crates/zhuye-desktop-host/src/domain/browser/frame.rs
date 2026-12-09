//! 零 Base64 浏览器实时像素帧载体定义。

use std::sync::Arc;

use zhuye_browser_ipc::BrowserTabId;

/// 宿主运行时投递给 UI 渲染器的最新浏览器像素帧载荷。
///
/// 彻底摆脱旧方案 Base64 字符串往返：
/// - CEF macOS 主路径直接传递 `IOSurface` 跨进程 Mach Port（GPUI 零拷贝包装为 `CVPixelBuffer`）；
/// - CEF 跨平台共享内存路径直接传递紧致 BGRA8 字节流；
/// - 外部 Chrome CDP screencast 降级路径先在后台线程解码 Base64 后传递纯 JPEG 二进制字节。
#[derive(Debug, Clone)]
pub enum BrowserFramePayload {
    /// macOS 跨进程 `IOSurface` Mach Send Port（零 CPU 拷贝）。
    #[cfg(target_os = "macos")]
    MacIoSurface {
        /// 来源标签页 ID。
        tab_id: BrowserTabId,
        /// Mach send right 句柄（由接收方消费）。
        mach_port: u32,
        /// 物理像素宽度。
        width: u32,
        /// 物理像素高度。
        height: u32,
        /// 设备缩放比。
        scale_factor: f32,
    },
    /// 原始 BGRA8 像素帧（无需图像解码）。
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
        bytes: Arc<[u8]>,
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
