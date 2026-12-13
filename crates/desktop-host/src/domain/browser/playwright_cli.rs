//! Playwright CLI（`@playwright/cli`）扩展运行时探测、技能目录、多内核发现与安全策略判定。
//!
//! 与内置 12 个原生 `browser_*` 工具及 CEF OSR / External Chrome 形成互补：
//! - 托管安装目录位于 `$ZHUYE_HOME/runtimes/playwright-cli/`，官方技能同步至 `$ZHUYE_HOME/skills/playwright-cli/`；
//! - 同时兼容发现用户系统 `PATH` / `~/.npm-global/bin` 中的 `playwright-cli`；
//! - 全程无 GUI 与异步 I/O 依赖，供宿主机安装器与状态快照共用。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;
use zhuye_protocol::{PermissionMode, RiskLevel};

use super::policy::{BrowserPolicyConfig, UrlPolicyVerdict, evaluate_url_policy};

/// 环境变量覆盖键：自定义 npm registry（如 `https://registry.npmmirror.com`）。
pub const NPM_REGISTRY_ENV: &str = "ZHUYE_NPM_REGISTRY";
/// 环境变量覆盖键：自定义 Playwright 浏览器二进制下载地址（Playwright 官方环境变量）。
pub const PLAYWRIGHT_DOWNLOAD_HOST_ENV: &str = "PLAYWRIGHT_DOWNLOAD_HOST";
/// 环境变量覆盖键：覆盖 `playwright-cli` 可执行文件路径。
pub const PLAYWRIGHT_CLI_BIN_ENV: &str = "ZHUYE_PLAYWRIGHT_CLI";
/// 国内默认推荐 npm 镜像。
pub const DEFAULT_CN_NPM_REGISTRY: &str = "https://registry.npmmirror.com";
/// 国内默认推荐 Playwright 浏览器二进制镜像。
pub const DEFAULT_CN_PLAYWRIGHT_MIRROR: &str = "https://npmmirror.com/mirrors/playwright";
/// Playwright CLI 所需最低 Node.js 主版本号。
pub const MIN_NODE_MAJOR: u32 = 20;

/// Playwright CLI 运行时、官方 Skill 与独立浏览器内核就绪状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaywrightCliStatus {
    /// 系统是否检测到可用的 `node` 可执行文件。
    pub node_available: bool,
    /// 检测到的 Node.js 版本串（若有，仅异步查询或读取缓存后填充）。
    pub node_version: Option<String>,
    /// 是否已定位到可用的 `playwright-cli`。
    pub cli_installed: bool,
    /// 解析到的 `@playwright/cli` 版本号（若读取到 `package.json`）。
    pub cli_version: Option<String>,
    /// 命中的 `playwright-cli` 可执行路径。
    pub cli_path: Option<PathBuf>,
    /// 安装来源标签（`"managed-runtime"` / `"system-path"` / `"env-override"`）。
    pub install_source: Option<String>,
    /// 官方 `playwright-cli` Skill 是否已同步至 `$ZHUYE_HOME/skills/playwright-cli/SKILL.md`。
    pub skill_installed: bool,
    /// 已安装的 Playwright 独立浏览器内核清单（如 `["chromium", "firefox"]`）。
    pub installed_browsers: Vec<String>,
    /// 当前运行中 ZhuYe 浏览器的可附着回环 CDP 地址（供 `attach --cdp=`）。
    pub cdp_attach_url: Option<String>,
    /// 是否正在执行安装/内核拉取/卸载操作。
    pub busy: bool,
    /// 最近状态说明或错误信息。
    pub message: Option<String>,
    /// 最近状态消息是否为错误（供 UI 着色，避免中文子串启发式匹配）。
    #[serde(default)]
    pub has_error: bool,
}

/// Playwright CLI 同步安装选项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaywrightInstallOptions {
    /// 可选自定义 npm 镜像前缀（如 `https://registry.npmmirror.com`）。
    pub mirror_override: Option<String>,
    /// 可选顺带安装的独立浏览器内核（如 `"chromium"` / `"firefox"` / `"webkit"`）。
    pub install_browser: Option<String>,
    /// 是否同步将技能写入用户生态目录（`~/.agents/skills/playwright-cli`）。
    pub sync_user_agents_skill: bool,
}

/// 返回托管 Playwright CLI 运行时根目录（`$ZHUYE_HOME/runtimes/playwright-cli`）。
pub fn playwright_cli_runtime_root() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["runtimes", "playwright-cli"])
}

/// 返回 `$ZHUYE_HOME/skills/playwright-cli` 目录路径。
pub fn playwright_cli_skill_dir() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["skills", "playwright-cli"])
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// 返回托管与用户常见 CLI bin 搜索目录集合（供 PATH 注入与可执行探测复用）。
pub fn candidate_cli_bin_dirs(managed_root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![
        managed_root.join("node_modules").join(".bin"),
        managed_root.join("bin"),
    ];
    if let Some(h) = user_home_dir() {
        dirs.push(h.join(".npm-global").join("bin"));
        dirs.push(h.join(".local").join("bin"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(local).join("Programs").join("nodejs"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/home/linuxbrew/.linuxbrew/bin"));
    }
    if let Ok(path_var) = std::env::var("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    dirs
}

fn bin_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![
            dir.join(format!("{name}.cmd")),
            dir.join(format!("{name}.exe")),
            dir.join(name),
        ]
    } else {
        vec![dir.join(name)]
    }
}

/// 在给定托管根目录与附加搜索路径下查找 `playwright-cli`（返回可执行路径与来源标签）。
pub fn discover_playwright_cli_in(
    managed_root: &Path,
    extra_dirs: &[PathBuf],
) -> Option<(PathBuf, &'static str)> {
    if let Ok(custom) = std::env::var(PLAYWRIGHT_CLI_BIN_ENV) {
        let p = PathBuf::from(custom.trim());
        if p.is_file() {
            return Some((p, "env-override"));
        }
    }
    for d in [
        managed_root.join("node_modules").join(".bin"),
        managed_root.join("bin"),
    ] {
        for cand in bin_candidates(&d, "playwright-cli") {
            if cand.is_file() {
                return Some((cand, "managed-runtime"));
            }
        }
    }
    for d in extra_dirs {
        for cand in bin_candidates(d, "playwright-cli") {
            if cand.is_file() {
                return Some((cand, "system-path"));
            }
        }
    }
    None
}

/// 在常见路径中查找 `node` / `npm` 可执行文件。
pub fn discover_tool_executable(name: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut dirs = extra_dirs.to_vec();
    if let Ok(path_var) = std::env::var("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/home/linuxbrew/.linuxbrew/bin"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(local).join("Programs").join("nodejs"));
        }
        if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(pf).join("nodejs"));
        }
    }
    for d in dirs {
        for cand in bin_candidates(&d, name) {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// 解析 `node -v` 输出（如 `"v24.13.0"`）为主版本号。
pub fn parse_node_major(raw: &str) -> Option<u32> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    clean.split('.').next()?.parse::<u32>().ok()
}

/// 从 `package.json` 快速读取已安装 `@playwright/cli` 版本号（零进程派生）。
pub fn read_cli_version_from_dirs(managed_root: &Path, cli_path: Option<&Path>) -> Option<String> {
    let mut candidates = vec![
        managed_root
            .join("node_modules")
            .join("@playwright")
            .join("cli")
            .join("package.json"),
    ];
    if let Some(bin) = cli_path
        && let Some(parent) = bin.parent()
    {
        // 兼容 `node_modules/.bin/playwright-cli` 与 `<prefix>/bin/playwright-cli` -> `../lib/node_modules/@playwright/cli/package.json`。
        candidates.push(
            parent
                .join("..")
                .join("@playwright")
                .join("cli")
                .join("package.json"),
        );
        candidates.push(
            parent
                .join("..")
                .join("lib")
                .join("node_modules")
                .join("@playwright")
                .join("cli")
                .join("package.json"),
        );
    }
    for pkg in candidates {
        if let Ok(text) = std::fs::read_to_string(&pkg)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(ver) = val.get("version").and_then(serde_json::Value::as_str)
        {
            return Some(ver.to_string());
        }
    }
    None
}

/// 解析 Playwright 默认浏览器缓存根目录（受 `PLAYWRIGHT_BROWSERS_PATH` 覆盖）。
pub fn playwright_browsers_cache_dir() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("PLAYWRIGHT_BROWSERS_PATH") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() && trimmed != "0" {
            return Some(PathBuf::from(trimmed));
        }
    }
    let home = user_home_dir();
    #[cfg(target_os = "macos")]
    {
        home.map(|h| h.join("Library/Caches/ms-playwright"))
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(local).join("ms-playwright"));
        }
        home.map(|h| h.join("AppData/Local/ms-playwright"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join("ms-playwright"));
        }
        home.map(|h| h.join(".cache/ms-playwright"))
    }
}

/// 扫描 Playwright 缓存目录下已安装的独立浏览器内核（`chromium` / `firefox` / `webkit`）。
pub fn installed_playwright_browsers_in(cache_dir: Option<&Path>) -> Vec<String> {
    let Some(dir) = cache_dir.filter(|d| d.is_dir()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let kind = if name.starts_with("chromium") {
            Some("chromium")
        } else if name.starts_with("firefox") {
            Some("firefox")
        } else if name.starts_with("webkit") {
            Some("webkit")
        } else {
            None
        };
        if let Some(k) = kind
            && !found.iter().any(|s| s == k)
        {
            found.push(k.to_string());
        }
    }
    found.sort();
    found
}

/// 纯文件 I/O 快路径采集当前 Playwright CLI 状态（可在锁内毫秒级调用）。
pub fn detect_playwright_cli_status(
    cdp_attach_url: Option<String>,
    busy: bool,
    has_error: bool,
    message: Option<String>,
    cached_node_version: Option<String>,
) -> PlaywrightCliStatus {
    let managed = playwright_cli_runtime_root();
    let search_dirs = candidate_cli_bin_dirs(&managed);
    let node_bin = discover_tool_executable("node", &search_dirs);
    let cli = discover_playwright_cli_in(&managed, &search_dirs);
    let cli_version = read_cli_version_from_dirs(&managed, cli.as_ref().map(|(p, _)| p.as_path()));
    let skill_installed = playwright_cli_skill_dir().join("SKILL.md").is_file();
    let browsers = installed_playwright_browsers_in(playwright_browsers_cache_dir().as_deref());
    PlaywrightCliStatus {
        node_available: node_bin.is_some(),
        node_version: cached_node_version,
        cli_installed: cli.is_some(),
        cli_version,
        cli_path: cli.as_ref().map(|(p, _)| p.clone()),
        install_source: cli.map(|(_, s)| s.to_string()),
        skill_installed,
        installed_browsers: browsers,
        cdp_attach_url,
        busy,
        message,
        has_error,
    }
}

/// 为 `browser_playwright` 工具参数判定审批模式与风险等级。
pub fn assess_playwright_args_risk(args: &[String]) -> (PermissionMode, RiskLevel) {
    let cmd = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(|s| s.to_ascii_lowercase());
    match cmd.as_deref() {
        Some(
            "list"
            | "tab-list"
            | "snapshot"
            | "find"
            | "console"
            | "requests"
            | "request"
            | "route-list"
            | "cookie-list"
            | "cookie-get"
            | "localstorage-list"
            | "localstorage-get"
            | "sessionstorage-list"
            | "sessionstorage-get"
            | "webmcp-list",
        ) => (PermissionMode::Auto, RiskLevel::Low),
        Some(
            "run-code" | "eval" | "state-save" | "state-load" | "install-browser" | "install"
            | "upload" | "drop" | "route" | "cookie-set" | "delete-data" | "kill-all",
        ) => (PermissionMode::Prompt, RiskLevel::High),
        _ => (PermissionMode::Auto, RiskLevel::Medium),
    }
}

/// 校验 `playwright-cli` 参数中的目标 URL 与高危开关，阻止 SSRF 与越权文件访问。
pub fn validate_playwright_command_urls(
    args: &[String],
    policy: &BrowserPolicyConfig,
) -> Result<(), String> {
    if args.is_empty() {
        return Err("browser_playwright 需要至少一个子命令参数".into());
    }
    for raw in args {
        let lower = raw.to_ascii_lowercase();
        if lower == "--allow-unrestricted-file-access"
            || lower.starts_with("--extension")
            || lower.starts_with("--config=")
        {
            return Err(format!("安全策略禁止向 playwright-cli 传递高权标志: {raw}"));
        }
        let maybe_url = raw
            .strip_prefix("--cdp=")
            .or_else(|| raw.strip_prefix("--endpoint="))
            .unwrap_or(raw.as_str());
        if (maybe_url.starts_with("http://")
            || maybe_url.starts_with("https://")
            || maybe_url.starts_with("file://")
            || maybe_url.starts_with("javascript:")
            || maybe_url.starts_with("data:"))
            && let Ok(parsed) = Url::parse(maybe_url)
        {
            let verdict = evaluate_url_policy(parsed.as_str(), policy);
            if let UrlPolicyVerdict::Deny(reason) = verdict {
                return Err(format!("URL 安全策略拦截 ({maybe_url}): {reason}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_major_parses_semver_strings() {
        assert_eq!(parse_node_major("v24.13.0\n"), Some(24));
        assert_eq!(parse_node_major("20.11.1"), Some(20));
        assert_eq!(parse_node_major("bad"), None);
    }

    #[test]
    fn discovers_managed_and_system_cli_and_browsers() {
        let tmp = tempfile::tempdir().unwrap();
        let managed = tmp.path().join("managed");
        let bin_dir = managed.join("node_modules/.bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let cli_name = if cfg!(windows) {
            "playwright-cli.cmd"
        } else {
            "playwright-cli"
        };
        std::fs::write(bin_dir.join(cli_name), "mock").unwrap();

        let pkg_dir = managed.join("node_modules/@playwright/cli");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join("package.json"), r#"{"version":"0.1.25"}"#).unwrap();

        let (found, src) = discover_playwright_cli_in(&managed, &[]).unwrap();
        assert_eq!(src, "managed-runtime");
        assert_eq!(
            read_cli_version_from_dirs(&managed, Some(&found)).as_deref(),
            Some("0.1.25")
        );

        let cache = tmp.path().join("ms-playwright");
        std::fs::create_dir_all(cache.join("chromium-1234")).unwrap();
        std::fs::create_dir_all(cache.join("firefox-5678")).unwrap();
        assert_eq!(
            installed_playwright_browsers_in(Some(&cache)),
            vec!["chromium".to_string(), "firefox".to_string()]
        );
    }

    #[test]
    fn validates_urls_and_classifies_risk() {
        let cfg = BrowserPolicyConfig::default();
        assert!(
            validate_playwright_command_urls(
                &["open".into(), "http://127.0.0.1:5173".into()],
                &cfg
            )
            .is_ok()
        );
        assert!(
            validate_playwright_command_urls(
                &["goto".into(), "http://169.254.169.254/latest".into()],
                &cfg
            )
            .is_err()
        );
        assert!(
            validate_playwright_command_urls(&["--allow-unrestricted-file-access".into()], &cfg)
                .is_err()
        );

        assert_eq!(
            assess_playwright_args_risk(&["snapshot".into()]),
            (PermissionMode::Auto, RiskLevel::Low)
        );
        assert_eq!(
            assess_playwright_args_risk(&["run-code".into(), "async p => p.title()".into()]),
            (PermissionMode::Prompt, RiskLevel::High)
        );
    }
}
