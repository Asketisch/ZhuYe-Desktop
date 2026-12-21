//! 宿主平台事件与异步调度抽象（剥离 Tauri 依赖）。
//!
//! 本模块定义 [`HostPlatformSink`] trait，由具体 GUI 运行时（GPUI 或过渡期
//! Tauri 壳）实现并注入 [`crate::state::MinimalAgent`]，确保宿主状态机与
//! 后台服务完全脱离 WebView/Tauri 绑定。

use std::any::Any;
use std::future::Future;
use std::pin::Pin;

/// 跨线程异步任务 future 装箱别名。
pub type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// 宿主向前端运行时发送异步事件、受控浏览器帧流与派发后台任务的抽象接口。
pub trait HostPlatformSink: Send + Sync + 'static {
    /// 向下转型为具体平台适配器（供过渡期 Tauri 专用命令读取 `AppHandle`）。
    fn as_any(&self) -> &dyn Any;

    /// 向前端推送一条协议事件（如 side-channel 终态补发）。
    fn emit_agent_event(&self, event: zhuye_protocol::Event);

    /// 向前端推送受控浏览器 CDP screencast 帧（base64 编码的 JPEG 数据）。
    ///
    /// GPUI 运行时优先通过 [`Self::emit_browser_frame_v2`] 接收零 Base64 载荷；
    /// 无头桥接器继续通过本方法转推 `zhuye_browser_frame` 事件。
    fn emit_browser_frame(&self, base64_jpeg: &str);

    /// 是否优先接收零 Base64 的二进制 / GPU 句柄帧流（为 `true` 时跳过冗余 Base64 编码）。
    fn prefers_binary_browser_frames(&self) -> bool {
        false
    }

    /// 向前端推送零 Base64 受控浏览器像素帧（支持 `IOSurface` / 原始 BGRA / 二进制 JPEG）。
    fn emit_browser_frame_v2(&self, _frame: crate::domain::browser::frame::BrowserFramePayload) {}

    /// 向前端广播受控浏览器多标签页与租约/接管状态快照。
    fn emit_browser_state(&self, _snapshot: crate::domain::browser::BrowserWorkbenchSnapshot) {}

    /// 向前端广播桌面端 WASM 插件注册表、SDUI 视图树/增量补丁、状态栏与授权事件。
    fn emit_desktop_plugin_event(&self, _event: zhuye_plugin_api::DesktopUiEvent) {}

    /// 在宿主异步运行时中派发后台任务。
    fn spawn_task(&self, fut: BoxFuture);
}
