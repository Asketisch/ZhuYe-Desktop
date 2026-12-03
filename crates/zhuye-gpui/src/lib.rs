//! 烛夜（ZhuYe）纯 Rust GPUI 桌面前端库根入口。
//!
//! 组织结构：
//! - [`app`]：Tokio 宿主机生命周期 + GPUI 120Hz 事件合批桥接；
//! - [`theme`]：Warm Graphite 语义设计 token 引擎 + `gpui-component` 调色盘注入；
//! - [`i18n`]：多语言词典（49 命名空间全量嵌入）+ `{key}` 插值；
//! - [`stores`]：Agent 状态机、62 变体全穷举 reducer、后台会话接管与壳层状态；
//! - [`os`]：原生系统菜单栏、Dock 徽标/唤醒、托盘、close-to-tray、文件对话框与通知。

pub mod app;
pub mod i18n;
pub mod os;
pub mod stores;
pub mod theme;
pub mod ui;
pub mod widgets;

#[cfg(test)]
#[path = "stores/contract_tests.rs"]
mod contract_tests;

#[cfg(test)]
mod perf_tests;

/// 初始化 `gpui-kit` 并运行无头烟雾测试兜底钩子。
pub fn init_app(cx: &mut gpui_kit::App) {
    gpui_kit::init(cx);
}
