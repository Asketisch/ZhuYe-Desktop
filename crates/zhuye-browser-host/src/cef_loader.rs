//! CEF（Chromium Embedded Framework）运行时动态定位与加载校验。

use std::ffi::c_int;
use std::path::{Path, PathBuf};

/// CEF 二进制库探针结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefProbeResult {
    /// 动态库主文件路径。
    pub library_path: PathBuf,
    /// `cef_version_info` 上报的主版本号（若符号可读）。
    pub major_version: Option<i32>,
    /// `cef_initialize` 入口是否就绪。
    pub initialize_symbol_present: bool,
}

/// 根据宿主操作系统与 CEF 根目录拼出主动态库路径。
pub fn cef_library_path(cef_dir: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        cef_dir
            .join("Chromium Embedded Framework.framework")
            .join("Chromium Embedded Framework")
    }
    #[cfg(target_os = "windows")]
    {
        cef_dir.join("libcef.dll")
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        cef_dir.join("libcef.so")
    }
}

/// 通过 `libloading` 在运行时探测 CEF 动态库架构与核心符号（无编译期 SDK 依赖）。
pub fn probe_cef_library(cef_dir: &Path) -> Result<CefProbeResult, String> {
    let lib_path = cef_library_path(cef_dir);
    if !lib_path.exists() {
        return Err(format!("未找到 CEF 动态库: {}", lib_path.display()));
    }
    // Safety: 仅只读打开共享库并查询标准 C 导出符号（`cef_version_info` / `cef_initialize`），不执行初始化。
    let lib = unsafe { libloading::Library::new(&lib_path) }
        .map_err(|e| format!("加载 CEF 动态库失败 ({}): {e}", lib_path.display()))?;

    let initialize_symbol_present =
        unsafe { lib.get::<*const std::ffi::c_void>(b"cef_initialize\0") }.is_ok();
    let major_version = unsafe {
        lib.get::<unsafe extern "C" fn(c_int) -> c_int>(b"cef_version_info\0")
            .ok()
            .map(|f| f(0))
    };

    Ok(CefProbeResult {
        library_path: lib_path,
        major_version,
        initialize_symbol_present,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_missing_cef_dir_reports_clear_error() {
        let dir = PathBuf::from("/tmp/zhuye-nonexistent-cef-dir-for-test");
        let err = probe_cef_library(&dir).unwrap_err();
        assert!(err.contains("未找到 CEF 动态库"));
    }
}
