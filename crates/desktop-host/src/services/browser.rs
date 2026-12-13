//! 桌面受控浏览器面板宿主服务门面（封装 `crate::browser_backend`）。
//!
//! 为 GPUI 原生浏览面板与无头桥接器提供统一的生命周期、多标签页、接管仲裁、
//! 导航、设备模拟、CEF 运行时管理与输入分发接口，隔离底层引擎细节。

use std::path::PathBuf;

use serde::Serialize;

pub use crate::browser_backend::input::{BrowserInputEvent, virtual_key_code, web_keyboard_code};
pub use crate::browser_backend::{
    BrowserStatusDto, activate_tab, back, cef_runtime_status, close_tab, devtools_inspect_url,
    dispatch_input, forward, install_cef_runtime, install_cef_runtime_from_archive,
    install_playwright_browser, install_playwright_cli, navigate, open_tab, park_tabs,
    playwright_cli_status, profile_dir, release_takeover, reload, restart_with_preferred_engine,
    set_device, set_viewport_with_scale, start, status, stop, stop_agent_action, stop_loading,
    take_over_tab, uninstall_cef_runtime, uninstall_playwright_cli, workbench_snapshot,
};
pub use crate::domain::browser::BrowserWorkbenchSnapshot;
pub use crate::domain::browser::frame::BrowserFramePayload;
pub use crate::domain::browser::playwright_cli::{PlaywrightCliStatus, PlaywrightInstallOptions};
pub use crate::domain::browser::runtime_manifest::CefRuntimeStatus;
pub use zhuye_browser_ipc::{
    BrowserEngineKind, BrowserTabId, BrowserTabSnapshot, DownloadItem, LeaseStateDto,
    TabLifecycleState,
};

/// 浏览器运行环境诊断摘要（与桥接端 `zhuye_browser_env` 同源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEnvInfo {
    pub executable_override: bool,
    pub profile_dir: PathBuf,
    pub cef_runtime: CefRuntimeStatus,
}

/// 查询当前受控浏览器环境配置摘要。
pub fn browser_env() -> BrowserEnvInfo {
    BrowserEnvInfo {
        executable_override: std::env::var("ZHUYE_BROWSER_EXECUTABLE").is_ok(),
        profile_dir: crate::browser_backend::profile_dir(),
        cef_runtime: cef_runtime_status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_service_exposes_profile_dir_and_key_mapping() {
        let env = browser_env();
        assert!(!env.profile_dir.as_os_str().is_empty());
        assert_eq!(virtual_key_code("Enter"), 13);
    }
}
