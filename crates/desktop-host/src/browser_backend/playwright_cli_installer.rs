//! Playwright CLI（`@playwright/cli`）隔离安装器、官方技能同步与多内核按需管理器。
//!
//! - 主 CLI 隔离安装于 `$ZHUYE_HOME/runtimes/playwright-cli/`（`npm install --prefix`），
//!   并支持国外直连与国内 `registry.npmmirror.com` 自动切换；
//! - 安装后自动复制 `@playwright/cli/skills/playwright-cli/` 到 `$ZHUYE_HOME/skills/playwright-cli/`，
//!   附带 `zhuye-cdp-attach.md` 指南并通过 `services::skills::rescan_extensions` 立即激活；
//! - Chromium / Firefox / WebKit 独立浏览器内核按需拉取（自动配置 `PLAYWRIGHT_DOWNLOAD_HOST` 国内加速）。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use super::actuator::BrowserActuator;
use super::devtools_inspect_url;
use crate::domain::browser::playwright_cli::{
    DEFAULT_CN_NPM_REGISTRY, DEFAULT_CN_PLAYWRIGHT_MIRROR, MIN_NODE_MAJOR, NPM_REGISTRY_ENV,
    PLAYWRIGHT_DOWNLOAD_HOST_ENV, PlaywrightCliStatus, PlaywrightInstallOptions,
    candidate_cli_bin_dirs, detect_playwright_cli_status, discover_playwright_cli_in,
    discover_tool_executable, parse_node_major, playwright_cli_runtime_root,
    playwright_cli_skill_dir,
};
use crate::state::MinimalAgent;

const NPM_INSTALL_TIMEOUT_SECS: u64 = 180;
const BROWSER_INSTALL_TIMEOUT_SECS: u64 = 300;

/// 异步采集 Playwright CLI 当前就绪状态（含真实 `node -v` 探测）。
pub async fn playwright_cli_status(agent: &MinimalAgent) -> PlaywrightCliStatus {
    let snap = agent.browser_actuator().snapshot().await;
    let mut status = snap.playwright_cli;
    if status.node_available && status.node_version.is_none() {
        status.node_version = probe_node_version().await.ok();
    }
    status
}

/// 同步快路径采集（零子进程派生，供 `build_snapshot_locked` 使用）。
pub(crate) fn quick_playwright_cli_status(
    busy: bool,
    has_error: bool,
    message: Option<String>,
) -> PlaywrightCliStatus {
    detect_playwright_cli_status(devtools_inspect_url(), busy, has_error, message, None)
}

/// 异步探测 `node -v` 并校验最低版本要求（Node.js >= 20）。
pub async fn probe_node_version() -> Result<String, String> {
    let managed = playwright_cli_runtime_root();
    let dirs = candidate_cli_bin_dirs(&managed);
    let node_bin = discover_tool_executable("node", &dirs).ok_or_else(|| {
        "未检测到 Node.js（需要 >= 20），请先安装 Node.js 或使用 Homebrew / nvm".to_string()
    })?;
    let mut cmd = Command::new(&node_bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.arg("-v").stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .map_err(|_| "检查 Node.js 版本超时".to_string())?
        .map_err(|e| format!("执行 node -v 失败: {e}"))?;
    if !out.status.success() {
        return Err("node -v 执行返回非零状态".to_string());
    }
    let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let major = parse_node_major(&ver).ok_or_else(|| format!("无法解析 Node.js 版本: {ver}"))?;
    if major < MIN_NODE_MAJOR {
        return Err(format!(
            "当前 Node.js 版本过低（{ver}，Playwright CLI 需要 >= v{MIN_NODE_MAJOR}.0.0）"
        ));
    }
    Ok(ver)
}

/// 一键同步安装 `@playwright/cli@latest` 到托管目录并同步官方 `SKILL.md` 到 `$ZHUYE_HOME/skills/`。
pub async fn install_playwright_cli(
    agent: &MinimalAgent,
    actuator: &BrowserActuator,
    opts: PlaywrightInstallOptions,
) -> Result<PlaywrightCliStatus, String> {
    set_pw_busy(
        agent,
        actuator,
        true,
        false,
        Some("正在检测 Node.js 环境…".into()),
    )
    .await;

    let node_ver = match probe_node_version().await {
        Ok(v) => v,
        Err(e) => {
            set_pw_busy(agent, actuator, false, true, Some(e.clone())).await;
            return Err(e);
        }
    };

    let managed = playwright_cli_runtime_root();
    let dirs = candidate_cli_bin_dirs(&managed);
    let npm_bin = match discover_tool_executable("npm", &dirs) {
        Some(p) => p,
        None => {
            let err = "未检测到 npm 可执行文件，请先安装完整的 Node.js + npm".to_string();
            set_pw_busy(agent, actuator, false, true, Some(err.clone())).await;
            return Err(err);
        }
    };

    let registries = npm_registry_candidates(opts.mirror_override.as_deref());
    let mut last_err = String::new();
    let mut installed_ok = false;

    for (label, reg) in registries {
        set_pw_busy(
            agent,
            actuator,
            true,
            false,
            Some(format!("正在通过 {label} 安装 @playwright/cli…")),
        )
        .await;
        match run_npm_install(&npm_bin, &managed, reg.as_deref(), &dirs).await {
            Ok(()) => {
                installed_ok = true;
                break;
            }
            Err(e) => last_err = format!("{label}: {e}"),
        }
    }

    if !installed_ok {
        let msg = format!("安装 @playwright/cli 失败（已尝试多路镜像）: {last_err}");
        set_pw_busy(agent, actuator, false, true, Some(msg.clone())).await;
        return Err(msg);
    }

    let skill_dir = playwright_cli_skill_dir();
    if let Err(e) = sync_skill_from_managed(&managed, &skill_dir) {
        let msg = format!("Playwright CLI 已安装，但同步 SKILL.md 失败: {e}");
        set_pw_busy(agent, actuator, false, true, Some(msg.clone())).await;
        return Err(msg);
    }
    if opts.sync_user_agents_skill
        && let Some(user_agents) = zhuye_config::paths::user_agents_skills_dir()
    {
        let _ = sync_skill_from_managed(&managed, &user_agents.join("playwright-cli"));
    }
    let _ = crate::services::skills::rescan_extensions(agent, Some(true), Some(false)).await;

    if let Some(browser_name) = opts
        .install_browser
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let cli_bin = discover_playwright_cli_in(&managed, &dirs)
            .map(|(p, _)| p)
            .ok_or_else(|| "安装完成但未找到 playwright-cli 可执行文件".to_string())?;
        set_pw_busy(
            agent,
            actuator,
            true,
            false,
            Some(format!("正在安装 Playwright {browser_name} 内核…")),
        )
        .await;
        if let Err(e) = run_install_browser(
            &cli_bin,
            browser_name,
            opts.mirror_override.as_deref(),
            &dirs,
        )
        .await
        {
            set_pw_busy(agent, actuator, false, true, Some(e.clone())).await;
            return Err(e);
        }
    }

    let summary =
        "Playwright CLI 与官方 Skill 已就绪，支持独立多内核与 --cdp 附着当前浏览器".to_string();
    set_pw_busy(agent, actuator, false, false, Some(summary.clone())).await;
    let mut status = detect_playwright_cli_status(
        devtools_inspect_url(),
        false,
        false,
        Some(summary),
        Some(node_ver),
    );
    status.node_available = true;
    Ok(status)
}

/// 为已安装的 `playwright-cli` 按需拉取指定独立浏览器内核（`chromium` / `firefox` / `webkit`）。
pub async fn install_playwright_browser(
    agent: &MinimalAgent,
    actuator: &BrowserActuator,
    browser: &str,
    mirror_override: Option<&str>,
) -> Result<PlaywrightCliStatus, String> {
    let browser = browser.trim().to_ascii_lowercase();
    if !matches!(browser.as_str(), "chromium" | "firefox" | "webkit") {
        return Err(format!("不支持的 Playwright 浏览器内核: {browser}"));
    }
    let managed = playwright_cli_runtime_root();
    let dirs = candidate_cli_bin_dirs(&managed);
    let (cli_bin, _) = discover_playwright_cli_in(&managed, &dirs)
        .ok_or_else(|| "尚未安装 playwright-cli，请先安装主扩展".to_string())?;

    set_pw_busy(
        agent,
        actuator,
        true,
        false,
        Some(format!("正在下载 Playwright {browser} 内核…")),
    )
    .await;
    match run_install_browser(&cli_bin, &browser, mirror_override, &dirs).await {
        Ok(()) => {
            let msg = format!("Playwright {browser} 内核已就绪");
            set_pw_busy(agent, actuator, false, false, Some(msg.clone())).await;
            Ok(detect_playwright_cli_status(
                devtools_inspect_url(),
                false,
                false,
                Some(msg),
                probe_node_version().await.ok(),
            ))
        }
        Err(e) => {
            set_pw_busy(agent, actuator, false, true, Some(e.clone())).await;
            Err(e)
        }
    }
}

/// 卸载托管 Playwright CLI 运行时与对应 Skill 目录（保留外部全局路径不受影响）。
pub async fn uninstall_playwright_cli(
    agent: &MinimalAgent,
    actuator: &BrowserActuator,
) -> Result<PlaywrightCliStatus, String> {
    let managed = playwright_cli_runtime_root();
    if managed.exists() {
        std::fs::remove_dir_all(&managed)
            .map_err(|e| format!("卸载 Playwright CLI 目录失败: {e}"))?;
    }
    let skill_dir = playwright_cli_skill_dir();
    if skill_dir.exists() {
        std::fs::remove_dir_all(&skill_dir)
            .map_err(|e| format!("移除 Playwright Skill 目录失败: {e}"))?;
    }
    let _ = crate::services::skills::rescan_extensions(agent, Some(true), Some(false)).await;
    let msg = "已卸载托管 Playwright CLI 与技能目录".to_string();
    set_pw_busy(agent, actuator, false, false, Some(msg.clone())).await;
    Ok(detect_playwright_cli_status(
        devtools_inspect_url(),
        false,
        false,
        Some(msg),
        probe_node_version().await.ok(),
    ))
}

fn npm_registry_candidates(mirror_override: Option<&str>) -> Vec<(&'static str, Option<String>)> {
    let mut out = Vec::new();
    let custom = mirror_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var(NPM_REGISTRY_ENV)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
    if let Some(url) = custom {
        let normalized = url.trim_end_matches('/').to_string();
        if normalized.contains("npmmirror") || normalized.contains("registry") {
            out.push(("自定义 npm 源", Some(normalized)));
        }
    } else {
        out.push(("npm 默认源", None));
    }
    if !out
        .iter()
        .any(|(_, u)| u.as_deref() == Some(DEFAULT_CN_NPM_REGISTRY))
    {
        out.push((
            "npmmirror 国内镜像",
            Some(DEFAULT_CN_NPM_REGISTRY.to_string()),
        ));
    }
    out
}

async fn run_npm_install(
    npm_bin: &Path,
    prefix: &Path,
    registry: Option<&str>,
    path_dirs: &[PathBuf],
) -> Result<(), String> {
    std::fs::create_dir_all(prefix).map_err(|e| format!("创建托管目录失败: {e}"))?;
    let mut cmd = Command::new(npm_bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.arg("install")
        .arg("--prefix")
        .arg(prefix)
        .arg("@playwright/cli@latest")
        .arg("--no-audit")
        .arg("--no-fund")
        .env("NO_UPDATE_NOTIFIER", "1")
        .env("CI", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    if let Some(reg) = registry {
        cmd.arg(format!("--registry={reg}"));
    }
    if let Ok(joined) = std::env::join_paths(path_dirs) {
        cmd.env("PATH", joined);
    }
    let out = tokio::time::timeout(Duration::from_secs(NPM_INSTALL_TIMEOUT_SECS), cmd.output())
        .await
        .map_err(|_| "npm 安装超时".to_string())?
        .map_err(|e| format!("调用 npm 失败: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail = stderr.lines().rev().take(4).collect::<Vec<_>>().join(" | ");
        return Err(format!("npm 退出码 {:?}: {tail}", out.status.code()));
    }
    Ok(())
}

async fn run_install_browser(
    cli_bin: &Path,
    browser: &str,
    mirror_override: Option<&str>,
    path_dirs: &[PathBuf],
) -> Result<(), String> {
    let hosts: Vec<Option<String>> = match mirror_override.map(str::trim).filter(|s| !s.is_empty())
    {
        Some(custom) => vec![
            Some(custom.trim_end_matches('/').to_string()),
            Some(DEFAULT_CN_PLAYWRIGHT_MIRROR.to_string()),
        ],
        None => match std::env::var(PLAYWRIGHT_DOWNLOAD_HOST_ENV) {
            Ok(val) if !val.trim().is_empty() => vec![Some(val.trim().to_string())],
            _ => vec![None, Some(DEFAULT_CN_PLAYWRIGHT_MIRROR.to_string())],
        },
    };
    let mut last_err = String::new();
    for host in hosts {
        let mut cmd = Command::new(cli_bin);
        crate::win_process::apply_windows_no_window_tokio(&mut cmd);
        cmd.arg("install-browser")
            .arg(browser)
            .env("NO_UPDATE_NOTIFIER", "1")
            .env("CI", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        if let Some(h) = &host {
            cmd.env(PLAYWRIGHT_DOWNLOAD_HOST_ENV, h);
        }
        if let Ok(joined) = std::env::join_paths(path_dirs) {
            cmd.env("PATH", joined);
        }
        match tokio::time::timeout(
            Duration::from_secs(BROWSER_INSTALL_TIMEOUT_SECS),
            cmd.output(),
        )
        .await
        {
            Ok(Ok(out)) if out.status.success() => return Ok(()),
            Ok(Ok(out)) => {
                let err = String::from_utf8_lossy(&out.stderr);
                last_err = err.lines().rev().take(4).collect::<Vec<_>>().join(" | ");
            }
            Ok(Err(e)) => last_err = e.to_string(),
            Err(_) => last_err = format!("下载 {browser} 内核超时"),
        }
    }
    Err(format!("安装 Playwright {browser} 内核失败: {last_err}"))
}

pub(crate) fn sync_skill_from_managed(
    managed_root: &Path,
    dest_skill_dir: &Path,
) -> Result<(), String> {
    let src_dir = managed_root
        .join("node_modules")
        .join("@playwright")
        .join("cli")
        .join("skills")
        .join("playwright-cli");
    let src_skill_md = src_dir.join("SKILL.md");
    if !src_skill_md.is_file() {
        return Err(format!("包内缺少官方技能文件: {}", src_skill_md.display()));
    }
    if dest_skill_dir.exists() {
        std::fs::remove_dir_all(dest_skill_dir).map_err(|e| format!("清理旧技能目录失败: {e}"))?;
    }
    copy_dir_recursive(&src_dir, dest_skill_dir)?;

    let refs = dest_skill_dir.join("references");
    let _ = std::fs::create_dir_all(&refs);
    let addendum = "# 附着到 ZhuYe Desktop 正在运行的内置浏览器\n\n\
当 ZhuYe 内置浏览器已启动时，会在对应 Profile 写入调试端口（CEF OSR 为 `$ZHUYE_HOME/cef-profile/DevToolsActivePort`，本机 Chrome 为 `$ZHUYE_HOME/browser-profile/DevToolsActivePort`）。\n\
若希望直接在当前可见页面录制 Playwright Trace、60fps 视频或执行 `run-code`，可直接调用原生工具：\n\
- `browser_playwright` 传入 `attach_current_browser: true`，宿主机将自动读取当前引擎的回环 CDP 地址完成 `attach --cdp=...`；\n\
- 或在终端阅读上述 `DevToolsActivePort` 首行端口后执行 `playwright-cli attach --cdp=http://127.0.0.1:<PORT>`。\n";
    let _ = std::fs::write(refs.join("zhuye-cdp-attach.md"), addendum);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("创建技能目录失败: {e}"))?;
    let entries = std::fs::read_dir(src).map_err(|e| format!("读取目录失败: {e}"))?;
    for entry in entries.flatten() {
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            std::fs::copy(&p, &target).map_err(|e| format!("复制文件失败: {e}"))?;
        }
    }
    Ok(())
}

async fn set_pw_busy(
    agent: &MinimalAgent,
    actuator: &BrowserActuator,
    busy: bool,
    has_error: bool,
    message: Option<String>,
) {
    let snap = {
        let mut guard = actuator.inner.lock().await;
        guard.pw_install_busy = busy;
        guard.pw_install_error = has_error;
        guard.pw_install_message = message;
        BrowserActuator::build_snapshot_locked(&guard)
    };
    actuator.broadcast_snapshot(agent, snap);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncs_skill_directory_and_writes_zhuye_attach_reference() {
        let tmp = tempfile::tempdir().unwrap();
        let pkg_skill = tmp
            .path()
            .join("managed/node_modules/@playwright/cli/skills/playwright-cli");
        std::fs::create_dir_all(pkg_skill.join("references")).unwrap();
        std::fs::write(
            pkg_skill.join("SKILL.md"),
            "---\nname: playwright-cli\n---\n",
        )
        .unwrap();
        std::fs::write(pkg_skill.join("references/tracing.md"), "# Tracing").unwrap();

        let dest = tmp.path().join("zhuye/skills/playwright-cli");
        sync_skill_from_managed(&tmp.path().join("managed"), &dest).unwrap();
        assert!(dest.join("SKILL.md").is_file());
        assert!(dest.join("references/tracing.md").is_file());
        assert!(dest.join("references/zhuye-cdp-attach.md").is_file());
    }

    #[test]
    fn npm_registry_candidates_include_cn_mirror_fallback() {
        let def = npm_registry_candidates(None);
        assert!(
            def.iter()
                .any(|(_, u)| u.as_deref() == Some(DEFAULT_CN_NPM_REGISTRY))
        );
        let custom = npm_registry_candidates(Some("https://npmmirror.example.com/"));
        assert_eq!(
            custom[0].1.as_deref(),
            Some("https://npmmirror.example.com")
        );
    }
}
