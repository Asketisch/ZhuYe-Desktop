//! 烛夜桌面端 WASM 插件公共契约（`zhuye:desktop@0.1.0`）。
//!
//! 本 crate 保持零 GUI 框架（`gpui`）、零异步运行时（`tokio`）与零 `wasmtime` 依赖，
//! 供 `desktop-host`、`gpui` 以及社区 Rust 插件 SDK 共享清单、权限、扩展点、
//! Schema-Driven Native UI（`UiNode`）与桌面事件信封。

pub mod contributions;
pub mod events;
pub mod manifest;
pub mod permissions;
pub mod ui_node;

#[cfg(test)]
mod tests;

pub use contributions::*;
pub use events::*;
pub use manifest::*;
pub use permissions::*;
pub use ui_node::*;

/// 当前桌面插件 API 清单版本（`desktop.toml` 中 `api_version`）。
pub const DESKTOP_PLUGIN_API_VERSION: u32 = 1;
/// 插件根目录下的桌面端扩展清单文件名。
pub const DESKTOP_PLUGIN_MANIFEST_FILE: &str = "desktop.toml";
/// 默认单个 WASM 插件线性内存上限（MiB）。
pub const DEFAULT_WASM_MEMORY_LIMIT_MB: u32 = 32;
/// 单个 WASM 插件硬性最大线性内存上限（MiB）。
pub const MAX_WASM_MEMORY_LIMIT_MB: u32 = 128;
/// 默认单个 WASM 插件单次调用超时（毫秒）。
pub const DEFAULT_WASM_CALL_TIMEOUT_MS: u64 = 2_000;
/// 渲染/提及等热路径强制钳制超时上限（毫秒）。
pub const MAX_RENDER_PATH_TIMEOUT_MS: u64 = 100;
/// 默认闲置休眠秒数（释放线性内存，KV 持久化无损）。
pub const DEFAULT_IDLE_HIBERNATE_SECS: u64 = 300;
/// 单个 `.wasm` 文件体积上限（字节，64 MiB）。
pub const MAX_WASM_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// 单个语言包 JSON 文件体积上限（字节，2 MiB）。
pub const MAX_LOCALE_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// 单个插件主题 TOML 文件体积上限（字节，256 KiB）。
pub const MAX_THEME_FILE_BYTES: u64 = 256 * 1024;
