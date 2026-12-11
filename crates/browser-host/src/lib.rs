//! `browser-host` —— 独立浏览器渲染 Sidecar 库与可执行程序（二进制 `zhuye-browser-host`）。
//!
//! 通过长度前缀 JSON IPC 与主宿主 `desktop-host` 通信，支持：
//! - CEF 动态库定位与架构签名验证（[`cef_loader`]）；
//! - 跨平台共享内存三缓冲帧写入与标签页会话状态机（[`session`]）；
//! - 回环控制通道建连与异步消息泵（[`server`]）。

#![deny(missing_docs)]

pub mod cef_loader;
#[cfg(feature = "cef-osr")]
pub mod cef_osr;
pub mod server;
pub mod session;
