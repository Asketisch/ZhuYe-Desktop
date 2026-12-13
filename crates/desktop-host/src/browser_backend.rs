//! 受控浏览器后端中枢：多标签页 `BrowserActuator`、CEF Sidecar + 外部 Chromium CDP 双引擎与原生 Agent 工具。
//!
//! 跨仓发现契约：本机 Chrome CDP 使用 `$ZHUYE_HOME/browser-profile/DevToolsActivePort`，
//! CEF Sidecar 使用 `$ZHUYE_HOME/cef-profile/DevToolsActivePort` 避免 Profile 锁冲突，
//! 旁路工具（`playwright-cli` / `chrome-devtools-mcp`）经 `devtools_inspect_url` 自动适配当前引擎；
//! 桌面 UI 与进程内 Agent 工具共用同一套 [`BrowserActuator`] 与 [`BrowserViewerTabDriver`]，
//! 支持多标签页停泊（Parked）、Session Lease、`USER_TAKEOVER`/`USER_STOP` 与零 Base64 实时帧流。

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use zhuye_browser::chrome;
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId, BrowserTabSnapshot};

pub mod actuator;
mod actuator_diag;
mod actuator_events;
mod actuator_tabs;
pub mod agent_tools;
mod agent_tools_capture;
mod agent_tools_debug;
mod agent_tools_interact;
mod agent_tools_playwright;
mod agent_tools_state;
mod cdp;
pub mod cdp_diagnostics;
pub mod cdp_route;
mod cef_archive;
pub mod cef_download;
pub mod cef_engine;
pub mod cef_installer;
mod cef_ipc;
pub mod driver;
pub mod driver_debug;
pub mod driver_emulation;
pub mod engine;
pub mod external_engine;
pub mod input;
mod keycodes;
pub mod nav;
mod page;
pub mod page_events;
pub mod playwright_cli_installer;

pub use actuator::BrowserActuator;
pub use input::BrowserInputEvent;

use crate::domain::browser::BrowserWorkbenchSnapshot;
use crate::domain::browser::playwright_cli::{PlaywrightCliStatus, PlaywrightInstallOptions};
use crate::domain::browser::runtime_manifest::{CefRuntimeStatus, detect_cef_runtime_status};

/// 面板状态 DTO（兼容旧 UI / 无头桥接调用面）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatusDto {
    /// 浏览器是否在运行。
    pub running: bool,
    /// 受控页面 URL（未知时为 null）。
    pub url: Option<String>,
    /// 页面标题（未知时为 null）。
    pub title: Option<String>,
    /// 面板帧流是否已启动。
    pub streaming: bool,
    /// 附加说明（如引擎类型或降级原因）。
    pub message: Option<String>,
}

/// 浏览器管理器：持有 [`BrowserActuator`] 实例（存放于 `MinimalAgentInner`）。
#[derive(Clone, Default)]
pub struct BrowserManager {
    pub(crate) actuator: BrowserActuator,
}

impl BrowserManager {
    /// 构建新的浏览器管理器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回底层 [`BrowserActuator`] 句柄。
    pub fn actuator(&self) -> &BrowserActuator {
        &self.actuator
    }
}

/// 解析当前实例的浏览器级 ws 端点（profile 的 `DevToolsActivePort`）。
pub(super) fn browser_ws_endpoint() -> Result<String, String> {
    let profile = chrome::profile_dir();
    let file = profile.join("DevToolsActivePort");
    let content = std::fs::read_to_string(&file)
        .map_err(|_| format!("DevToolsActivePort 不存在({}),浏览器未启动", file.display()))?;
    let (port, path) = chrome::parse_devtools_active_port(&content)
        .ok_or_else(|| "DevToolsActivePort 格式异常".to_string())?;
    Ok(chrome::browser_ws_url(port, &path))
}

/// 在浏览器级连接上取第一个 page target。
pub(super) async fn first_page_target_on(conn: &mut cdp::CdpConnection) -> Result<Value, String> {
    let result = conn
        .command("Target.getTargets", json!({}))
        .await
        .map_err(|e| format!("Target.getTargets 失败: {e}"))?;
    result
        .get("targetInfos")
        .and_then(Value::as_array)
        .and_then(|targets| {
            targets
                .iter()
                .find(|t| t.get("type").and_then(Value::as_str) == Some("page"))
                .cloned()
        })
        .ok_or_else(|| "浏览器无 page target".to_string())
}

/// 打开短连接解析第一个 page target。
pub(super) async fn first_page_target(ws_url: &str) -> Result<Value, String> {
    let mut conn = cdp::CdpConnection::connect(ws_url)
        .await
        .map_err(|e| format!("CDP 连接失败: {e}"))?;
    first_page_target_on(&mut conn).await
}

fn workbench_to_status_dto(snap: &BrowserWorkbenchSnapshot) -> BrowserStatusDto {
    let active = snap
        .active_tab_id
        .as_ref()
        .and_then(|id| snap.tabs.iter().find(|t| &t.tab_id == id))
        .or_else(|| snap.tabs.first());
    let streaming =
        active.is_some_and(|t| t.lifecycle == zhuye_browser_ipc::TabLifecycleState::Active);
    BrowserStatusDto {
        running: snap.running,
        url: active.map(|t| t.url.clone()).filter(|u| !u.is_empty()),
        title: active.map(|t| t.title.clone()).filter(|s| !s.is_empty()),
        streaming,
        message: snap.message.clone(),
    }
}

/// 启动受控浏览器（必要时）并恢复默认标签页帧流。
pub async fn start(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let (_, tab_id) = actuator.ensure_ready(agent, None).await?;
    let snap = actuator.activate_tab(agent, &tab_id).await?;
    Ok(workbench_to_status_dto(&snap))
}

/// 停止面板与引擎释放全部受控标签页。
pub async fn stop(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let snap = agent.browser_actuator().stop_all(agent).await;
    Ok(workbench_to_status_dto(&snap))
}

/// 查询当前浏览器状态（无副作用，不启动实例）。
pub async fn status(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let snap = agent.browser_actuator().snapshot().await;
    Ok(workbench_to_status_dto(&snap))
}

/// 查询完整多标签页与租约/接管/运行时快照。
pub async fn workbench_snapshot(agent: &crate::state::MinimalAgent) -> BrowserWorkbenchSnapshot {
    agent.browser_actuator().snapshot().await
}

/// 导航当前激活（或指定）标签页到目标 URL。
pub async fn navigate(
    agent: &crate::state::MinimalAgent,
    raw_url: &str,
) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let policy = actuator.policy().await;
    if let crate::domain::browser::policy::UrlPolicyVerdict::Deny(reason) =
        crate::domain::browser::policy::evaluate_url_policy(raw_url, &policy)
    {
        return Err(reason);
    }
    let (engine, tab_id) = actuator.ensure_ready(agent, None).await?;
    let meta = driver::navigate(engine.as_ref(), &tab_id, raw_url).await?;
    actuator.update_tab_meta(agent, &tab_id, meta).await;
    status(agent).await
}

/// 后退一步。
pub async fn back(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let (engine, tab_id) = actuator
        .active_engine_and_tab(None)
        .await
        .ok_or_else(|| "浏览器面板未启动".to_string())?;
    let meta = driver::history_step(engine.as_ref(), &tab_id, -1).await?;
    actuator.update_tab_meta(agent, &tab_id, meta).await;
    status(agent).await
}

/// 前进一步。
pub async fn forward(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let (engine, tab_id) = actuator
        .active_engine_and_tab(None)
        .await
        .ok_or_else(|| "浏览器面板未启动".to_string())?;
    let meta = driver::history_step(engine.as_ref(), &tab_id, 1).await?;
    actuator.update_tab_meta(agent, &tab_id, meta).await;
    status(agent).await
}

/// 刷新当前页面。
pub async fn reload(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let (engine, tab_id) = actuator
        .active_engine_and_tab(None)
        .await
        .ok_or_else(|| "浏览器面板未启动".to_string())?;
    let meta = driver::reload(engine.as_ref(), &tab_id).await?;
    actuator.update_tab_meta(agent, &tab_id, meta).await;
    status(agent).await
}

/// 停止加载当前页面。
pub async fn stop_loading(agent: &crate::state::MinimalAgent) -> Result<BrowserStatusDto, String> {
    let actuator = agent.browser_actuator();
    let (engine, tab_id) = actuator
        .active_engine_and_tab(None)
        .await
        .ok_or_else(|| "浏览器面板未启动".to_string())?;
    driver::stop_loading(engine.as_ref(), &tab_id).await?;
    status(agent).await
}

/// 调整当前或指定标签页的设备模拟视口尺寸。
pub async fn set_device(
    agent: &crate::state::MinimalAgent,
    width: u32,
    height: u32,
) -> Result<BrowserStatusDto, String> {
    set_viewport_with_scale(agent, None, width, height, 1.0).await?;
    status(agent).await
}

/// 调整指定标签页的逻辑视口尺寸与高分屏缩放比。
pub async fn set_viewport_with_scale(
    agent: &crate::state::MinimalAgent,
    tab_id: Option<&BrowserTabId>,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> Result<(), String> {
    let Some((engine, tid)) = agent.browser_actuator().active_engine_and_tab(tab_id).await else {
        return Err("浏览器面板未启动，无法调整视口尺寸".to_string());
    };
    engine.resize_tab(&tid, width, height, scale_factor).await
}

/// 向当前激活标签页派发输入事件。
pub async fn dispatch_input(
    agent: &crate::state::MinimalAgent,
    event: BrowserInputEvent,
) -> Result<(), String> {
    let Some((engine, tid)) = agent.browser_actuator().active_engine_and_tab(None).await else {
        return Err("浏览器面板未启动(先在面板里启动浏览器)".to_string());
    };
    engine.dispatch_input(&tid, event).await
}

/// 新建标签页。
pub async fn open_tab(
    agent: &crate::state::MinimalAgent,
    url: Option<&str>,
) -> Result<BrowserTabSnapshot, String> {
    agent.browser_actuator().open_tab(agent, None, url).await
}

/// 切换激活标签页。
pub async fn activate_tab(
    agent: &crate::state::MinimalAgent,
    tab_id: &BrowserTabId,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent.browser_actuator().activate_tab(agent, tab_id).await
}

/// 停泊标签页（`tab_id = None` 时停泊全部，面板隐藏省电用）。
pub async fn park_tabs(
    agent: &crate::state::MinimalAgent,
    tab_id: Option<&BrowserTabId>,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent.browser_actuator().park_tab(agent, tab_id).await
}

/// 关闭指定标签页。
pub async fn close_tab(
    agent: &crate::state::MinimalAgent,
    tab_id: &BrowserTabId,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent.browser_actuator().close_tab(agent, tab_id).await
}

/// 用户点击接管（`USER_TAKEOVER`）。
pub async fn take_over_tab(
    agent: &crate::state::MinimalAgent,
    tab_id: Option<&BrowserTabId>,
    reason: Option<String>,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent
        .browser_actuator()
        .take_over_tab(agent, tab_id, reason)
        .await
}

/// 用户点击交还控制权给 Agent。
pub async fn release_takeover(
    agent: &crate::state::MinimalAgent,
    tab_id: Option<&BrowserTabId>,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent
        .browser_actuator()
        .release_takeover(agent, tab_id)
        .await
}

/// 用户点击停止当前 Agent 浏览器动作（`USER_STOP`）。
pub async fn stop_agent_action(
    agent: &crate::state::MinimalAgent,
    tab_id: Option<&BrowserTabId>,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent
        .browser_actuator()
        .stop_agent_action(agent, tab_id)
        .await
}

/// 查询 CEF 运行时状态。
pub fn cef_runtime_status() -> CefRuntimeStatus {
    let exe = std::env::current_exe().ok();
    detect_cef_runtime_status(exe.as_deref(), None, None, None, None, false)
}

/// 按需下载安装内嵌 CEF 运行时。
pub async fn install_cef_runtime(
    agent: &crate::state::MinimalAgent,
    mirror_override: Option<&str>,
) -> Result<PathBuf, String> {
    let actuator = agent.browser_actuator();
    cef_installer::install_cef_runtime(agent, &actuator, mirror_override).await
}

/// 从本地离线压缩包（`.tar.xz` / `.tar.bz2` / `.tar.gz`）导入并安装内嵌 CEF 扩展。
pub async fn install_cef_runtime_from_archive(
    agent: &crate::state::MinimalAgent,
    archive_path: &std::path::Path,
) -> Result<PathBuf, String> {
    let actuator = agent.browser_actuator();
    cef_installer::install_cef_runtime_from_local_archive(agent, &actuator, archive_path).await
}

/// 在已安装 CEF 零拷贝与本机 Chrome CDP 间热切换并保留当前打开标签页。
pub async fn restart_with_preferred_engine(
    agent: &crate::state::MinimalAgent,
    preferred: BrowserEngineKind,
) -> Result<BrowserWorkbenchSnapshot, String> {
    agent
        .browser_actuator()
        .switch_engine_preference(agent, preferred)
        .await
}

/// 卸载按需下载的 CEF 运行时。
pub async fn uninstall_cef_runtime(agent: &crate::state::MinimalAgent) -> Result<(), String> {
    let actuator = agent.browser_actuator();
    cef_installer::uninstall_cef_runtime(agent, &actuator).await
}

/// 查询 Playwright CLI 与独立浏览器内核就绪状态。
pub async fn playwright_cli_status(agent: &crate::state::MinimalAgent) -> PlaywrightCliStatus {
    playwright_cli_installer::playwright_cli_status(agent).await
}

/// 一键同步安装 `@playwright/cli` 到托管目录并同步官方 `SKILL.md`。
pub async fn install_playwright_cli(
    agent: &crate::state::MinimalAgent,
    opts: PlaywrightInstallOptions,
) -> Result<PlaywrightCliStatus, String> {
    let actuator = agent.browser_actuator();
    playwright_cli_installer::install_playwright_cli(agent, &actuator, opts).await
}

/// 为已安装的 Playwright CLI 按需拉取指定独立浏览器内核（`chromium` / `firefox` / `webkit`）。
pub async fn install_playwright_browser(
    agent: &crate::state::MinimalAgent,
    browser: &str,
    mirror_override: Option<&str>,
) -> Result<PlaywrightCliStatus, String> {
    let actuator = agent.browser_actuator();
    playwright_cli_installer::install_playwright_browser(agent, &actuator, browser, mirror_override)
        .await
}

/// 卸载托管 Playwright CLI 与对应技能目录。
pub async fn uninstall_playwright_cli(
    agent: &crate::state::MinimalAgent,
) -> Result<PlaywrightCliStatus, String> {
    let actuator = agent.browser_actuator();
    playwright_cli_installer::uninstall_playwright_cli(agent, &actuator).await
}

static ACTIVE_BROWSER_PROFILE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// CEF Sidecar 专属用户数据目录（与本机 Chrome `$ZHUYE_HOME/browser-profile` 隔离，避免 Profile 文件锁/Keychain 冲突）。
pub fn cef_profile_dir() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["cef-profile"])
}

/// 记录当前活动浏览器引擎对应的 Profile 目录，供 `devtools_inspect_url` / `profile_dir` 精准路由。
pub(super) fn set_active_profile_dir(profile: Option<PathBuf>) {
    if let Ok(mut guard) = ACTIVE_BROWSER_PROFILE.write() {
        *guard = profile;
    }
}

/// 仅当当前活动 Profile 与指定目录一致时清理标记，避免旧引擎退出时覆盖新引擎状态。
pub(super) fn clear_active_profile_if(profile: &Path) {
    if let Ok(mut guard) = ACTIVE_BROWSER_PROFILE.write()
        && guard.as_deref() == Some(profile)
    {
        *guard = None;
    }
}

/// 写入或覆盖 `<profile>/DevToolsActivePort`，供旁路调试与 Playwright `--cdp` 发现。
pub(super) fn write_devtools_active_port(profile: &Path, port: u16, ws_path: Option<&str>) {
    if port == 0 {
        return;
    }
    let path = ws_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("/devtools/browser");
    let _ = std::fs::write(
        profile.join("DevToolsActivePort"),
        format!("{port}\n{path}\n"),
    );
}

fn devtools_inspect_url_in(profile: &Path) -> Option<String> {
    let content = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let (port, _) = chrome::parse_devtools_active_port(&content)?;
    Some(format!("http://127.0.0.1:{port}"))
}

/// 返回当前生效的浏览器 Profile 目录（优先运行中引擎，否则在已安装 CEF 时指向 `cef-profile`）。
pub fn profile_dir() -> PathBuf {
    if let Ok(guard) = ACTIVE_BROWSER_PROFILE.read()
        && let Some(dir) = guard.as_ref()
    {
        return dir.clone();
    }
    if cef_runtime_status().installed {
        cef_profile_dir()
    } else {
        chrome::profile_dir()
    }
}

/// 返回当前运行时 Chrome DevTools 调试前端 HTTP URL（用于面板一键打开 DevTools）。
pub fn devtools_inspect_url() -> Option<String> {
    if let Ok(guard) = ACTIVE_BROWSER_PROFILE.read()
        && let Some(dir) = guard.as_ref()
    {
        return devtools_inspect_url_in(dir);
    }
    devtools_inspect_url_in(&chrome::profile_dir())
        .or_else(|| devtools_inspect_url_in(&cef_profile_dir()))
}

#[cfg(test)]
mod agent_tools_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_dto_is_camel_case() {
        let dto = BrowserStatusDto {
            running: true,
            url: Some("https://example.com".into()),
            title: None,
            streaming: true,
            message: None,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("running").is_some());
        assert!(json.get("streaming").is_some());
        assert!(json.get("title").is_some());
    }
}
