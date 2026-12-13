//! 受控浏览器纯领域模型与安全契约。
//!
//! 本子域保持零 GUI 与零 Tokio 异步调度依赖，提供：
//! - [`tab`]：多标签页与停泊（Parked）生命周期状态；
//! - [`lease`]：Session Lease 控制权租约、`USER_TAKEOVER` / `USER_STOP` 仲裁；
//! - [`policy`]：URL 策略、Parked Op 高危分级、文件上传门控与下载安全路由；
//! - [`snapshot`]：可及性树裁剪与 `[ref=eN]` 元素绑定表；
//! - [`frame`]：零 Base64 像素帧载体（macOS `IOSurface` / 原始 BGRA / 兼容 JPEG）；
//! - [`runtime_manifest`]：CEF 运行时平台清单与按需安装发现逻辑；
//! - [`runtime_release`]：GitHub `browser-runtime-v*` 最新发布版本探测与协议协商；
//! - [`playwright_cli`]：Playwright CLI 扩展运行时发现、内核清单与安全策略判定；
//! - [`ipc`]：宿主与 Sidecar 进程间共享控制协议与三缓冲环（重导出 `zhuye_browser_ipc`）。

pub use zhuye_browser_ipc as ipc;

pub mod frame;
pub mod lease;
pub mod playwright_cli;
pub mod policy;
pub mod runtime_manifest;
pub mod runtime_release;
pub mod snapshot;
pub mod tab;

use serde::{Deserialize, Serialize};
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId, BrowserTabSnapshot, DownloadItem};

use playwright_cli::PlaywrightCliStatus;
use runtime_manifest::CefRuntimeStatus;

/// 桌面工作台浏览器聚合状态快照（推往 GPUI `BrowserStore` 与状态查询）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BrowserWorkbenchSnapshot {
    /// 底层当前活跃引擎类型。
    pub engine_kind: BrowserEngineKind,
    /// 当前是否至少有一个存活的浏览器实例/标签页。
    pub running: bool,
    /// 当前激活标签页 ID（若有）。
    pub active_tab_id: Option<BrowserTabId>,
    /// 全部受控标签页快照列表（含后台停泊 `Parked` 标签页）。
    pub tabs: Vec<BrowserTabSnapshot>,
    /// 受控下载记录列表（最近在前）。
    pub downloads: Vec<DownloadItem>,
    /// CEF 运行时按需安装与就绪状态。
    pub cef_runtime: CefRuntimeStatus,
    /// Playwright CLI 运行时与多内核就绪状态。
    #[serde(default)]
    pub playwright_cli: PlaywrightCliStatus,
    /// 附加说明或降级提示。
    pub message: Option<String>,
    /// 当前激活标签页的页面级 IME 光标矩形 `[x, y, width, height]`（逻辑像素，供系统输入法候选窗定位）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ime_bounds: Option<[f32; 4]>,
}
