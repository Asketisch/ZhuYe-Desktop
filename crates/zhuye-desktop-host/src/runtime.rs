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
    /// GPUI 运行时在收到后于后台线程解码为 RGBA 并直传 GPU 纹理；
    /// 过渡期 Tauri 适配器则直接经 `zhuye_browser_frame` 事件转推 WebView。
    fn emit_browser_frame(&self, base64_jpeg: &str);

    /// 在宿主异步运行时中派发后台任务。
    fn spawn_task(&self, fut: BoxFuture);
}
