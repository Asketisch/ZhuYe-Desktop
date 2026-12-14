//! CEF 嵌入式浏览器内置运行时定位与状态探测（零在线下载，全平台随主包内置）。
//!
//! 发现优先级：
//! 1. 环境变量 `ZHUYE_CEF_DIR` / `ZHUYE_BROWSER_HOST` 显式覆盖（开发调试或自备 SDK）；
//! 2. 应用包内置目录：
//!    - macOS：`ZhuYe.app/Contents/Frameworks/ZhuyeBrowserHost.app/Contents/{MacOS/zhuye-browser-host,Frameworks}`
//!    - Linux / Windows：`<exe_dir>/zhuye-browser-host[.exe]` 与 `<exe_dir>/cef/`
//! 3. 本地源码 `target/<profile>/` 开发构建输出目录（便于 `cargo run` 直接加载本地 `cef-dll-sys` SDK）。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_browser_ipc::IPC_PROTOCOL_VERSION;

/// 环境变量覆盖键：指定本地已解压的 CEF 运行时目录。
pub const CEF_DIR_ENV: &str = "ZHUYE_CEF_DIR";
/// 环境变量覆盖键：指定自定义 `zhuye-browser-host` Sidecar 可执行文件路径。
pub const SIDECAR_BIN_ENV: &str = "ZHUYE_BROWSER_HOST";
/// 内置运行时元数据文件名（位于 macOS `ZhuyeBrowserHost.app/Contents/Resources/` 或 Linux/Windows `cef/`）。
pub const RUNTIME_META_FILENAME: &str = "runtime-meta.json";
/// 钉定的 CEF 发行版本号。
pub const PINNED_CEF_VERSION: &str = "158.0.7+g8900448+chromium-158.0.8127.108";

/// CEF 内置运行时就绪状态快照（透传至浏览器面板与扩展中心）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CefRuntimeStatus {
    /// 是否已定位到可用的 CEF 运行时库。
    pub installed: bool,
    /// 是否同时存在可执行 Sidecar 二进制。
    pub sidecar_available: bool,
    /// 是否来自应用主包内置（而非环境变量或外部开发覆盖）。
    #[serde(default)]
    pub bundled: bool,
    /// 命中的 CEF 运行时目录（若已安装）。
    pub runtime_dir: Option<PathBuf>,
    /// 钉定或内置元信息声明的 CEF 版本串。
    pub version: String,
    /// 状态补充说明或诊断文本。
    pub message: Option<String>,
    /// 命中的 Sidecar 可执行文件路径（若有）。
    #[serde(default)]
    pub sidecar_path: Option<PathBuf>,
    /// 内置运行时元数据声明的桌面发版版本。
    #[serde(default)]
    pub installed_release_version: Option<String>,
    /// 命中的运行时是否支持真实 `cef-osr` 零拷贝渲染。
    #[serde(default)]
    pub cef_osr_enabled: bool,
    /// 最近状态消息是否为错误（供 UI 着色提示）。
    #[serde(default)]
    pub has_error: bool,
}

/// 随主包落盘的 `runtime-meta.json` 内置运行时元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRuntimeMeta {
    /// 随主包构建的发行版本。
    pub release_version: String,
    /// 内嵌 CEF 版本。
    pub cef_version: String,
    /// 对齐的 IPC 协议版本。
    pub ipc_protocol_version: u32,
    /// 目标平台标识。
    pub platform: String,
    /// 运行时来源（`"built-in"` 等）。
    pub source: String,
    /// 相对锚定根的 Sidecar 路径。
    pub sidecar_rel_path: String,
    /// 相对锚定根的 CEF 运行时路径。
    pub cef_rel_path: String,
    /// 是否启用了 `cef-osr`。
    #[serde(default)]
    pub cef_osr: bool,
}

/// 检查给定目录是否真实包含平台对应的 CEF 共享库。
pub fn has_cef_binary(dir: &Path) -> bool {
    if !dir.exists() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        dir.join("Chromium Embedded Framework.framework").exists()
            || dir
                .join("Release/Chromium Embedded Framework.framework")
                .exists()
    }
    #[cfg(target_os = "windows")]
    {
        dir.join("libcef.dll").exists() || dir.join("Release/libcef.dll").exists()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        dir.join("libcef.so").exists() || dir.join("Release/libcef.so").exists()
    }
}

/// 读取指定元数据目录或文件对应的 `runtime-meta.json`（若存在且合法）。
pub fn read_installed_meta(dir: &Path) -> Option<InstalledRuntimeMeta> {
    let raw = std::fs::read_to_string(dir.join(RUNTIME_META_FILENAME)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// 在 Cargo 本地构建输出目录探测开发态 SDK，同时兼容 Cargo v1（`build/cef-dll-sys-*/out/cef_*`）
/// 与 Cargo 1.100+ v2（`build/cef-dll-sys/<hash>/out/cef_*`）布局。
fn discover_dev_build_cef_dir(exe_dir: &Path) -> Option<PathBuf> {
    let build_dir = exe_dir.join("build");
    let entries = std::fs::read_dir(build_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with("cef-dll-sys") {
            continue;
        }
        let path = entry.path();
        // Cargo v1 布局：`build/cef-dll-sys-<hash>/out/<cef_*>`
        if let Some(found) = scan_cef_out_dir(&path.join("out")) {
            return Some(found);
        }
        // Cargo 1.100+ v2 布局：`build/cef-dll-sys/<hash>/out/<cef_*>`
        if name_str == "cef-dll-sys"
            && let Ok(hashes) = std::fs::read_dir(&path)
        {
            for hash_entry in hashes.flatten() {
                if let Some(found) = scan_cef_out_dir(&hash_entry.path().join("out")) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn scan_cef_out_dir(out_dir: &Path) -> Option<PathBuf> {
    let subs = std::fs::read_dir(out_dir).ok()?;
    for sub in subs.flatten() {
        let candidate = sub.path();
        if has_cef_binary(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn discover_bundled_cef_dir(exe_path: Option<&Path>) -> Option<PathBuf> {
    let exe = exe_path?;
    #[cfg(target_os = "macos")]
    if let Some(contents) = exe.parent().and_then(Path::parent) {
        for candidate in [
            contents
                .join("Frameworks")
                .join("ZhuyeBrowserHost.app/Contents/Frameworks"),
            contents.join("Frameworks"),
            contents.join("Resources").join("cef"),
        ] {
            if has_cef_binary(&candidate) {
                return Some(candidate);
            }
        }
    }
    let dir = exe.parent()?;
    let bundled = dir.join("cef");
    has_cef_binary(&bundled).then_some(bundled)
}

fn discover_bundled_sidecar(exe_path: Option<&Path>) -> Option<PathBuf> {
    let dir = exe_path.and_then(Path::parent)?;
    let bin_name = if cfg!(windows) {
        "zhuye-browser-host.exe"
    } else {
        "zhuye-browser-host"
    };
    #[cfg(target_os = "macos")]
    if let Some(contents) = dir.parent() {
        let bundled = contents
            .join("Frameworks/ZhuyeBrowserHost.app/Contents/MacOS")
            .join(bin_name);
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    let sibling = dir.join(bin_name);
    sibling.is_file().then_some(sibling)
}

/// 定位当前可用的 CEF 运行时目录（环境变量覆盖 > 应用主包内置 > 本地构建目录）。
pub fn discover_cef_runtime_dir(exe_path: Option<&Path>) -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var(CEF_DIR_ENV) {
        let p = PathBuf::from(env_dir.trim());
        return has_cef_binary(&p).then_some(p);
    }
    if let Some(bundled) = discover_bundled_cef_dir(exe_path) {
        return Some(bundled);
    }
    exe_path
        .and_then(Path::parent)
        .and_then(discover_dev_build_cef_dir)
}

/// 定位 `zhuye-browser-host` Sidecar 可执行文件。
pub fn discover_sidecar_executable(exe_path: Option<&Path>) -> Option<PathBuf> {
    if let Ok(custom) = std::env::var(SIDECAR_BIN_ENV) {
        let p = PathBuf::from(custom.trim());
        return p.is_file().then_some(p);
    }
    discover_bundled_sidecar(exe_path)
}

fn read_bundled_meta(runtime_dir: &Path, exe_path: Option<&Path>) -> Option<InstalledRuntimeMeta> {
    if let Some(meta) = read_installed_meta(runtime_dir) {
        return Some(meta);
    }
    #[cfg(target_os = "macos")]
    if let Some(contents) = runtime_dir.parent() {
        let res_dir = contents.join("Resources");
        if let Some(meta) = read_installed_meta(&res_dir) {
            return Some(meta);
        }
    }
    if let Some(exe_contents) = exe_path.and_then(Path::parent).and_then(Path::parent) {
        let res_dir = exe_contents.join("Resources");
        if let Some(meta) = read_installed_meta(&res_dir) {
            return Some(meta);
        }
    }
    None
}

/// 统一采集当前环境 CEF 内置运行时就绪快照（无外网下载，纯本地探测）。
pub fn detect_cef_runtime_status(
    exe_path: Option<&Path>,
    message: Option<String>,
    has_error: bool,
) -> CefRuntimeStatus {
    let env_cef = std::env::var(CEF_DIR_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty());
    let env_sidecar = std::env::var(SIDECAR_BIN_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty());

    let runtime_dir = discover_cef_runtime_dir(exe_path);
    let sidecar_path = discover_sidecar_executable(exe_path);

    let bundled = env_cef.is_none()
        && env_sidecar.is_none()
        && discover_bundled_cef_dir(exe_path).is_some()
        && discover_bundled_sidecar(exe_path).is_some();

    let meta = runtime_dir
        .as_deref()
        .and_then(|dir| read_bundled_meta(dir, exe_path));

    let cef_osr_enabled = match &meta {
        Some(m) => m.cef_osr && m.ipc_protocol_version == IPC_PROTOCOL_VERSION,
        None => runtime_dir.is_some() && sidecar_path.is_some(),
    };

    CefRuntimeStatus {
        installed: runtime_dir.is_some(),
        sidecar_available: sidecar_path.is_some(),
        bundled,
        runtime_dir,
        version: meta
            .as_ref()
            .map(|m| m.cef_version.clone())
            .unwrap_or_else(|| PINNED_CEF_VERSION.to_string()),
        message,
        sidecar_path,
        installed_release_version: meta.as_ref().map(|m| m.release_version.clone()),
        cef_osr_enabled,
        has_error,
    }
}

#[cfg(test)]
#[path = "runtime_manifest_tests.rs"]
mod tests;
