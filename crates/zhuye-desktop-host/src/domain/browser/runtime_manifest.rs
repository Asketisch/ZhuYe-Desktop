//! CEF 嵌入式浏览器独立运行时扩展清单、加速镜像解析与本机发现。
//!
//! 分发与发现优先级：
//! 1. 环境变量 `ZHUYE_CEF_DIR` / `ZHUYE_BROWSER_HOST` 显式覆盖（开发调试或自备 SDK）；
//! 2. 应用包内置资源目录（`--with-cef` 打包时附带）；
//! 3. `$ZHUYE_HOME/runtimes/cef/current/`（扩展中心一键下载或离线 `.tar.xz` 导入落盘目录）。
//!
//! 中国大陆与全球下载路由：
//! `用户自定义镜像（ZHUYE_CEF_MIRROR_URL / UI）` → `gh-proxy.com` → `ghfast.top` → `GitHub Releases 直连`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zhuye_browser_ipc::IPC_PROTOCOL_VERSION;

/// 环境变量覆盖键：指定本地已解压的 CEF 运行时目录。
pub const CEF_DIR_ENV: &str = "ZHUYE_CEF_DIR";
/// 环境变量覆盖键：指定自定义扩展下载镜像或代理前缀。
pub const CEF_MIRROR_ENV: &str = "ZHUYE_CEF_MIRROR_URL";
/// 环境变量覆盖键：指定自定义 `zhuye-browser-host` Sidecar 可执行文件路径。
pub const SIDECAR_BIN_ENV: &str = "ZHUYE_BROWSER_HOST";
/// 环境变量覆盖键：指定自定义 Release 宿主仓库（`<owner>/<repo>`）。
pub const RUNTIME_REPO_ENV: &str = "ZHUYE_BROWSER_RUNTIME_REPO";
/// 环境变量覆盖键：指定自定义 Release tag（默认钉定同协议兼容 tag）。
pub const RUNTIME_TAG_ENV: &str = "ZHUYE_BROWSER_RUNTIME_TAG";

/// 默认托管 Release 的 GitHub 仓库。
pub const DEFAULT_RUNTIME_REPO: &str = "Asketisch/ZhuYe-Desktop";
/// 默认钉定的浏览器运行时扩展 Release tag。
pub const PINNED_BROWSER_RUNTIME_TAG: &str = "browser-runtime-v0.1.0";
/// Release 清单文件名。
pub const RUNTIME_MANIFEST_FILENAME: &str = "browser-runtime-manifest.json";
/// 已安装运行时元数据文件名（写入 `current/` 根目录）。
pub const RUNTIME_META_FILENAME: &str = "runtime-meta.json";
/// 钉定的 CEF 发行版本号。
pub const PINNED_CEF_VERSION: &str = "158.0.7+g8900448+chromium-158.0.8127.108";

const BUILTIN_GITHUB_PROXIES: &[(&str, &str)] = &[
    ("gh-proxy.com", "https://gh-proxy.com/"),
    ("ghfast.top", "https://ghfast.top/"),
];

/// CEF 运行时扩展按需下载与就绪状态（对外透传至扩展中心与浏览器面板）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CefRuntimeStatus {
    /// 是否已定位到可用的 CEF 运行时库。
    pub installed: bool,
    /// 是否同时存在可执行 Sidecar 二进制。
    pub sidecar_available: bool,
    /// 命中的 CEF 运行时目录（若已安装）。
    pub runtime_dir: Option<PathBuf>,
    /// 钉定或已安装的 CEF 版本串。
    pub version: String,
    /// 当前正在执行下载安装的进度百分比（`None` = 空闲）。
    pub install_progress_pct: Option<u8>,
    /// 状态说明或最近一次错误文本。
    pub message: Option<String>,
    /// 命中的 Sidecar 可执行文件路径（若有）。
    #[serde(default)]
    pub sidecar_path: Option<PathBuf>,
    /// 已安装扩展包声明的发布版本（来自 `runtime-meta.json`）。
    #[serde(default)]
    pub installed_release_version: Option<String>,
    /// 已安装扩展是否声明启用了真实 `cef-osr` 渲染。
    #[serde(default)]
    pub cef_osr_enabled: bool,
    /// 当前活跃下载源名称（下载中可见）。
    #[serde(default)]
    pub active_mirror: Option<String>,
    /// 当前实时下载速率（KiB/s，下载中可见）。
    #[serde(default)]
    pub speed_kbps: Option<u64>,
}

/// 单个平台在 Release 清单中的归档描述。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimePlatformAsset {
    /// 单平台压缩包文件名（如 `zhuye-browser-cef-0.1.0-macosarm64.tar.xz`）。
    pub filename: String,
    /// 小写 hex SHA-256 校验摘要。
    pub sha256: String,
    /// 归档文件精确字节大小。
    pub size_bytes: u64,
    /// 解压根目录下 Sidecar 可执行文件的相对路径。
    pub sidecar_rel_path: String,
    /// 解压根目录下 CEF 运行时目录的相对路径。
    pub cef_rel_path: String,
    /// 该归档中的 Sidecar 是否编译了真实 `cef-osr` 特性。
    #[serde(default)]
    pub cef_osr: bool,
}

/// `browser-runtime-manifest.json` 跨平台分发清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserRuntimeManifest {
    /// 清单模式版本（当前为 `1`）。
    pub schema_version: u32,
    /// 扩展包发行版本（如 `"0.1.0"`）。
    pub release_version: String,
    /// 打包内嵌的 CEF 版本号。
    pub cef_version: String,
    /// 要求的 `zhuye-browser-ipc` 协议版本号。
    pub ipc_protocol_version: u32,
    /// 清单生成时间戳（RFC3339，可选）。
    #[serde(default)]
    pub generated_at: Option<String>,
    /// 按平台键索引的下载制品表（键如 `macosarm64` / `windows64` / `linux64`）。
    pub platforms: HashMap<String, RuntimePlatformAsset>,
}

/// 落盘至 `current/runtime-meta.json` 的已安装运行时元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRuntimeMeta {
    /// 扩展包发行版本。
    pub release_version: String,
    /// 内嵌 CEF 版本。
    pub cef_version: String,
    /// 对齐的 IPC 协议版本。
    pub ipc_protocol_version: u32,
    /// 目标平台标识。
    pub platform: String,
    /// 安装来源（`"github-release"` / `"offline-archive"` / `"local-package"`）。
    pub source: String,
    /// 相对 `current/` 的 Sidecar 路径。
    pub sidecar_rel_path: String,
    /// 相对 `current/` 的 CEF 运行时路径。
    pub cef_rel_path: String,
    /// 是否启用了 `cef-osr`。
    #[serde(default)]
    pub cef_osr: bool,
}

/// 单个带名称标识的下载候选地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorCandidate {
    /// 源显示名（如 `"gh-proxy.com"` / `"GitHub 直连"`）。
    pub label: String,
    /// 完整 HTTPS 请求地址。
    pub url: String,
}

/// 兼容结构：描述单个平台架构的原始 CEF 二进制制品名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefPlatformArtifact {
    /// 平台标识（如 `"macosarm64"` / `"macosx64"` / `"windows64"` / `"linux64"`）。
    pub cef_platform: &'static str,
    /// 归档扩展名（默认 `"tar.bz2"`）。
    pub archive_ext: &'static str,
    /// 分发文件名模板。
    pub archive_name: String,
    /// 期望 SHA-256。
    pub expected_sha256: Option<&'static str>,
}

/// 返回当前宿主 OS + 架构对应的规范 CEF / 扩展平台键（macOS arm64 为 `macosarm64`）。
pub fn current_platform_slug() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("macosarm64"),
        ("macos", "x86_64") => Some("macosx64"),
        ("windows", "x86_64") => Some("windows64"),
        // Windows x86（i686）此前未映射，`current_platform_slug()` 返回 None
        // 导致安装器测试在 windows-x86 腿崩溃（run 48369682283 实证）。
        ("windows", "x86") => Some("windows32"),
        ("windows", "aarch64") => Some("windowsarm64"),
        ("linux", "x86_64") => Some("linux64"),
        ("linux", "aarch64") => Some("linuxarm64"),
        _ => None,
    }
}

/// 解析当前宿主平台对应的原始 CEF 制品描述。
pub fn current_platform_artifact(version: &str) -> Option<CefPlatformArtifact> {
    let cef_platform = current_platform_slug()?;
    let encoded_ver = version.replace('+', "%2B");
    let archive_name = format!("cef_binary_{encoded_ver}_{cef_platform}_minimal.tar.bz2");
    Some(CefPlatformArtifact {
        cef_platform,
        archive_ext: "tar.bz2",
        archive_name,
        expected_sha256: None,
    })
}

/// 返回当前生效的扩展 GitHub Release 仓库与 tag。
pub fn effective_runtime_repo_and_tag() -> (String, String) {
    let repo = std::env::var(RUNTIME_REPO_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RUNTIME_REPO.to_string());
    let tag = std::env::var(RUNTIME_TAG_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| PINNED_BROWSER_RUNTIME_TAG.to_string());
    (repo, tag)
}

/// 构造 GitHub Releases 标准资产原始直链。
pub fn github_release_asset_url(repo: &str, tag: &str, file_name: &str) -> String {
    let repo = repo.trim().trim_matches('/');
    let tag = tag.trim().trim_matches('/');
    let file = file_name.trim().trim_start_matches('/');
    format!("https://github.com/{repo}/releases/download/{tag}/{file}")
}

/// 生成按优先级排序的多路加速候选地址表（自定义镜像 → 内置代理链 → GitHub 直连）。
pub fn resolve_candidate_urls(
    github_url: &str,
    file_name: &str,
    mirror_override: Option<&str>,
) -> Vec<MirrorCandidate> {
    let mut out = Vec::new();
    let mut push_unique = |label: String, url: String| {
        if !url.is_empty() && !out.iter().any(|c: &MirrorCandidate| c.url == url) {
            out.push(MirrorCandidate { label, url });
        }
    };

    if let Some(custom_raw) = mirror_override.map(str::trim).filter(|s| !s.is_empty()) {
        let trimmed = custom_raw.trim_end_matches('/');
        if trimmed.ends_with(".json") {
            let url = if file_name == RUNTIME_MANIFEST_FILENAME {
                trimmed.to_string()
            } else {
                let parent = trimmed.rsplit_once('/').map_or(trimmed, |(p, _)| p);
                format!("{parent}/{file_name}")
            };
            push_unique("自定义源".to_string(), url);
        } else if looks_like_github_proxy(trimmed) {
            push_unique(
                "自定义加速代理".to_string(),
                format!("{trimmed}/{github_url}"),
            );
        } else {
            push_unique("自定义镜像".to_string(), format!("{trimmed}/{file_name}"));
            push_unique("自定义代理".to_string(), format!("{trimmed}/{github_url}"));
        }
    }

    for (label, prefix) in BUILTIN_GITHUB_PROXIES {
        let base = prefix.trim_end_matches('/');
        push_unique((*label).to_string(), format!("{base}/{github_url}"));
    }
    push_unique("GitHub 直连".to_string(), github_url.to_string());
    out
}

fn looks_like_github_proxy(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    lower.contains("gh-proxy")
        || lower.contains("ghproxy")
        || lower.contains("ghfast")
        || lower.ends_with("https:")
}

/// 兼容旧签名的单源下载地址解析。
pub fn resolve_download_url(
    artifact: &CefPlatformArtifact,
    mirror_override: Option<&str>,
) -> String {
    let base = mirror_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://cef-builds.spotifycdn.com")
        .trim_end_matches('/');
    format!("{base}/{}", artifact.archive_name)
}

/// 返回 CEF 运行时默认存储根目录（`$ZHUYE_HOME/runtimes/cef`）。
pub fn cef_runtimes_root() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["runtimes", "cef"])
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

/// 读取目录下的 `runtime-meta.json`（若存在且合法）。
pub fn read_installed_meta(current_dir: &Path) -> Option<InstalledRuntimeMeta> {
    let raw = std::fs::read_to_string(current_dir.join(RUNTIME_META_FILENAME)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// 写出 `runtime-meta.json` 至安装根目录。
pub fn write_installed_meta(dir: &Path, meta: &InstalledRuntimeMeta) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建运行时元数据目录失败: {e}"))?;
    let json =
        serde_json::to_string_pretty(meta).map_err(|e| format!("序列化运行时元数据失败: {e}"))?;
    std::fs::write(dir.join(RUNTIME_META_FILENAME), json)
        .map_err(|e| format!("写入运行时元数据失败: {e}"))
}

/// 校验路径位于给定根目录内部（防 `runtime-meta.json` 被篡改指向外部路径）。
fn resolve_safe_rel(base: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel.trim());
    // Windows 上 `/abs/path` 无盘符前缀不算 `is_absolute`，必须显式拒绝
    // `RootDir`，否则 runtime-meta.json 可用根相对绝对路径逃逸 base 目录。
    if p.is_absolute()
        || p.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(if rel.trim() == "." || rel.trim().is_empty() {
        base.to_path_buf()
    } else {
        base.join(p)
    })
}

/// 在指定根目录内定位可用的 CEF 运行时库目录（支持自定义根以便单测）。
pub fn discover_cef_runtime_dir_in(root: &Path, exe_path: Option<&Path>) -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var(CEF_DIR_ENV) {
        let p = PathBuf::from(env_dir.trim());
        return has_cef_binary(&p).then_some(p);
    }

    if let Some(exe) = exe_path {
        #[cfg(target_os = "macos")]
        if let Some(contents) = exe.parent().and_then(Path::parent) {
            for candidate in [
                contents.join("Resources").join("cef"),
                contents.join("Frameworks"),
                contents
                    .join("Frameworks")
                    .join("ZhuyeBrowserHost.app/Contents/Frameworks"),
            ] {
                if has_cef_binary(&candidate) {
                    return Some(candidate);
                }
            }
        }
        if let Some(dir) = exe.parent() {
            let bundled = dir.join("cef");
            if has_cef_binary(&bundled) {
                return Some(bundled);
            }
        }
    }

    let current = root.join("current");
    if let Some(meta) = read_installed_meta(&current)
        && let Some(cef_dir) = resolve_safe_rel(&current, &meta.cef_rel_path)
        && has_cef_binary(&cef_dir)
    {
        return Some(cef_dir);
    }
    #[cfg(target_os = "macos")]
    {
        let bundle_fw = current.join("ZhuyeBrowserHost.app/Contents/Frameworks");
        if has_cef_binary(&bundle_fw) {
            return Some(bundle_fw);
        }
    }
    has_cef_binary(&current).then_some(current)
}

/// 定位当前可用的 CEF 运行时目录。
pub fn discover_cef_runtime_dir(exe_path: Option<&Path>) -> Option<PathBuf> {
    discover_cef_runtime_dir_in(&cef_runtimes_root(), exe_path)
}

/// 在指定根目录内定位 `zhuye-browser-host` Sidecar 可执行文件。
pub fn discover_sidecar_executable_in(root: &Path, exe_path: Option<&Path>) -> Option<PathBuf> {
    if let Ok(custom) = std::env::var(SIDECAR_BIN_ENV) {
        let p = PathBuf::from(custom.trim());
        return p.is_file().then_some(p);
    }
    let bin_name = if cfg!(windows) {
        "zhuye-browser-host.exe"
    } else {
        "zhuye-browser-host"
    };
    if let Some(dir) = exe_path.and_then(Path::parent) {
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
        if sibling.is_file() {
            return Some(sibling);
        }
    }

    let current = root.join("current");
    if let Some(meta) = read_installed_meta(&current)
        && let Some(sidecar) = resolve_safe_rel(&current, &meta.sidecar_rel_path)
        && sidecar.is_file()
    {
        return Some(sidecar);
    }
    #[cfg(target_os = "macos")]
    {
        let bundle_bin = current
            .join("ZhuyeBrowserHost.app/Contents/MacOS")
            .join(bin_name);
        if bundle_bin.is_file() {
            return Some(bundle_bin);
        }
    }
    let flat = current.join(bin_name);
    flat.is_file().then_some(flat)
}

/// 定位 `zhuye-browser-host` Sidecar 可执行文件。
pub fn discover_sidecar_executable(exe_path: Option<&Path>) -> Option<PathBuf> {
    discover_sidecar_executable_in(&cef_runtimes_root(), exe_path)
}

/// 统一采集当前环境 CEF 扩展就绪快照（供宿主服务与工作台状态快照共用）。
pub fn detect_cef_runtime_status(
    exe_path: Option<&Path>,
    progress_pct: Option<u8>,
    message: Option<String>,
    active_mirror: Option<String>,
    speed_kbps: Option<u64>,
) -> CefRuntimeStatus {
    let runtime_dir = discover_cef_runtime_dir(exe_path);
    let sidecar_path = discover_sidecar_executable(exe_path);
    let meta = read_installed_meta(&cef_runtimes_root().join("current"));
    CefRuntimeStatus {
        installed: runtime_dir.is_some(),
        sidecar_available: sidecar_path.is_some(),
        runtime_dir,
        version: meta
            .as_ref()
            .map(|m| m.cef_version.clone())
            .unwrap_or_else(|| PINNED_CEF_VERSION.to_string()),
        install_progress_pct: progress_pct,
        message,
        sidecar_path,
        installed_release_version: meta.as_ref().map(|m| m.release_version.clone()),
        cef_osr_enabled: meta
            .as_ref()
            .is_some_and(|m| m.cef_osr && m.ipc_protocol_version == IPC_PROTOCOL_VERSION),
        active_mirror,
        speed_kbps,
    }
}

#[cfg(test)]
#[path = "runtime_manifest_tests.rs"]
mod tests;
