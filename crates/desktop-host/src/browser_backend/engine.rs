//! 浏览器底层执行引擎抽象（统一 CEF Sidecar 与外部本机 Chrome CDP 降级后端）。

use std::path::Path;

use async_trait::async_trait;
use serde_json::Value;
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId};

use super::input::BrowserInputEvent;

/// 引擎上抛给宿主协调器的异步事件。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// 标签页导航/标题/加载状态变更。
    TabStateChanged {
        tab_id: BrowserTabId,
        url: Option<String>,
        title: Option<String>,
        can_go_back: Option<bool>,
        can_go_forward: Option<bool>,
        loading: Option<bool>,
    },
    /// 收到页面控制台输出或异常日志。
    ConsoleLog {
        tab_id: BrowserTabId,
        level: String,
        text: String,
    },
    /// 收到网络响应错误或失败请求。
    NetworkError {
        tab_id: BrowserTabId,
        url: String,
        status: i64,
        detail: String,
    },
    /// 页面触发下载状态更新。
    DownloadUpdated {
        item: zhuye_browser_ipc::DownloadItem,
    },
    /// 引擎底层异常或连接断开。
    EngineFault {
        tab_id: Option<BrowserTabId>,
        message: String,
    },
    /// 页面内 IME 光标矩形更新（逻辑像素）。
    ImeBoundsChanged {
        tab_id: BrowserTabId,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    /// 细粒度 CDP 诊断、网络生命周期、跨域子帧与请求拦截事件。
    Diagnostics(super::cdp_diagnostics::CdpDiagEvent),
}

/// 受控浏览器引擎统一接口。
#[async_trait]
pub trait BrowserEngine: Send + Sync {
    /// 返回引擎形态标识（CEF OSR 或外部 Chrome CDP）。
    fn kind(&self) -> BrowserEngineKind;

    /// 创建一个新标签页（分配渲染视口并附着持久 CDP 会话）。
    async fn create_tab(
        &self,
        tab_id: &BrowserTabId,
        initial_url: Option<&str>,
        viewport: (u32, u32),
        scale_factor: f32,
    ) -> Result<(), String>;

    /// 关闭标签页并回收对应资源。
    async fn close_tab(&self, tab_id: &BrowserTabId) -> Result<(), String>;

    /// 切换标签页激活/停泊（Parked）态：`visible = false` 停视频流但保持页面与 CDP 附着。
    async fn set_tab_visible(&self, tab_id: &BrowserTabId, visible: bool) -> Result<(), String>;

    /// 更新标签页渲染视口尺寸与高分屏缩放系数。
    async fn resize_tab(
        &self,
        tab_id: &BrowserTabId,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), String>;

    /// 在目标标签页的持久 CDP 会话上执行命令并返回 `result`。
    async fn send_cdp(
        &self,
        tab_id: &BrowserTabId,
        method: &str,
        params: Value,
    ) -> Result<Value, String>;

    /// 在目标标签页（含可选 OOPIF 子帧 `session_id`）上执行 CDP 命令。
    async fn send_cdp_session(
        &self,
        tab_id: &BrowserTabId,
        _session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.send_cdp(tab_id, method, params).await
    }

    /// 向目标标签页注入原生输入（鼠标/滚轮/键盘/IME/手势）。
    async fn dispatch_input(
        &self,
        tab_id: &BrowserTabId,
        event: BrowserInputEvent,
    ) -> Result<(), String>;

    /// 更新受控下载输出根目录。
    async fn set_download_dir(&self, dir: &Path) -> Result<(), String>;

    /// 优雅停止底层引擎与受管子进程。
    async fn shutdown(&self);
}
