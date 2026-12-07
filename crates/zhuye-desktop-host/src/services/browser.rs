//! 桌面受控浏览器面板宿主服务门面（封装 `crate::browser_backend`）。
//!
//! 为 GPUI 原生浏览面板与无头桥接器提供统一的生命周期、导航、设备模拟与输入分发接口，
//! 隔离底层 CDP 连接细节，避免适配层直接依赖内部 `browser_backend` 模块。

use std::path::PathBuf;

use serde::Serialize;

pub use crate::browser_backend::input::{BrowserInputEvent, virtual_key_code};
pub use crate::browser_backend::{
    BrowserStatusDto, back, dispatch_input, forward, navigate, profile_dir, reload, set_device,
    start, status, stop,
};

/// 浏览器运行环境诊断摘要（与桥接端 `zhuye_browser_env` 同源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEnvInfo {
    pub executable_override: bool,
    pub profile_dir: PathBuf,
}

/// 查询当前受控浏览器环境配置摘要。
pub fn browser_env() -> BrowserEnvInfo {
    BrowserEnvInfo {
        executable_override: std::env::var("ZHUYE_BROWSER_EXECUTABLE").is_ok(),
        profile_dir: crate::browser_backend::profile_dir(),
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
