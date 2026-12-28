//! 外部本机 Chrome / Edge / Chromium 降级执行引擎（实现 [`BrowserEngine`]）。
//!
//! 与内建 [`super::chrome`] 共用 `$ZHUYE_HOME/browser-profile/DevToolsActivePort` 发现契约：
//! - 若本机或插件已启动隔离实例则直接 attach；否则拉起 headless 新实例；
//! - 支持多标签页（首 Tab 复用默认 page target，后续 Tab 通过 `Target.createTarget` 创建）；
//! - 每个 Tab 持有各自一条持久多路复用 [`page::run_page_session`] 会话。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use super::chrome;
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId};

use super::cdp::CdpConnection;
use super::engine::{BrowserEngine, EngineEvent};
use super::input::BrowserInputEvent;
use super::page::{self, PageCommand};
use crate::HostPlatformSink;

struct ExternalTabSession {
    target_id: String,
    owned_target: bool,
    cmd_tx: mpsc::Sender<PageCommand>,
    cancel: CancellationToken,
}

struct ExternalRuntime {
    browser_ws: String,
    process: Option<chrome::BrowserProcess>,
    tabs: HashMap<BrowserTabId, ExternalTabSession>,
    initial_tab_claimed: bool,
}

/// 外部本机 Chromium CDP 持久连接引擎。
pub struct ExternalCdpEngine {
    sink: Arc<dyn HostPlatformSink>,
    events_tx: mpsc::Sender<EngineEvent>,
    state: Arc<Mutex<ExternalRuntime>>,
}

impl ExternalCdpEngine {
    /// 启动或附着隔离 profile 本机 Chromium 实例并构建引擎。
    pub async fn connect_or_launch(
        sink: Arc<dyn HostPlatformSink>,
        events_tx: mpsc::Sender<EngineEvent>,
    ) -> Result<Self, String> {
        let (browser_ws, process) = ensure_external_browser().await?;
        super::set_active_profile_dir(Some(chrome::profile_dir()));
        Ok(Self {
            sink,
            events_tx,
            state: Arc::new(Mutex::new(ExternalRuntime {
                browser_ws,
                process,
                tabs: HashMap::new(),
                initial_tab_claimed: false,
            })),
        })
    }

    async fn sender_for(&self, tab_id: &BrowserTabId) -> Result<mpsc::Sender<PageCommand>, String> {
        let guard = self.state.lock().await;
        guard
            .tabs
            .get(tab_id)
            .map(|t| t.cmd_tx.clone())
            .ok_or_else(|| format!("标签页不存在或未附着: {tab_id}"))
    }
}

async fn ensure_external_browser() -> Result<(String, Option<chrome::BrowserProcess>), String> {
    if let Ok(ws) = super::browser_ws_endpoint()
        && super::first_page_target(&ws).await.is_ok()
    {
        return Ok((ws, None));
    }
    let executable = chrome::discover_executable().ok_or_else(|| {
        "本机未找到 Chrome/Chromium/Edge，且未安装内嵌 CEF 运行时；可设 ZHUYE_BROWSER_EXECUTABLE 或在面板安装内嵌浏览器".to_string()
    })?;
    let profile = chrome::profile_dir();
    // 修复原因/依据：chrome::launch 内含最长 15s 的同步 DevToolsActivePort sleep 轮询，必须移出异步 worker。
    let (process, port, path) = tokio::task::spawn_blocking(move || {
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        let process = chrome::launch(&executable, &profile, true).map_err(|e| e.to_string())?;
        let (port, path) = process.devtools_port().map_err(|e| e.to_string())?;
        Ok::<_, String>((process, port, path))
    })
    .await
    .map_err(|e| format!("启动外部浏览器任务异常终止: {e}"))??;
    let ws_url = chrome::browser_ws_url(port, &path);
    Ok((ws_url, Some(process)))
}

#[async_trait]
impl BrowserEngine for ExternalCdpEngine {
    fn kind(&self) -> BrowserEngineKind {
        BrowserEngineKind::ExternalCdp
    }

    async fn create_tab(
        &self,
        tab_id: &BrowserTabId,
        initial_url: Option<&str>,
        viewport: (u32, u32),
        scale_factor: f32,
    ) -> Result<(), String> {
        // 仅短锁读取并占用首个复用标记，随后立即释放状态锁，禁止在持锁状态跨越网络 CDP await。
        let (is_first, browser_ws) = {
            let mut guard = self.state.lock().await;
            if guard.tabs.contains_key(tab_id) {
                return Ok(());
            }
            let first = !guard.initial_tab_claimed && guard.tabs.is_empty();
            if first {
                guard.initial_tab_claimed = true;
            }
            (first, guard.browser_ws.clone())
        };
        let (target_id, owned_target) = if is_first {
            let target = match super::first_page_target(&browser_ws).await {
                Ok(t) => t,
                Err(err) => {
                    self.state.lock().await.initial_tab_claimed = false;
                    return Err(err);
                }
            };
            let tid = target
                .get("targetId")
                .and_then(Value::as_str)
                .ok_or_else(|| "page target 缺 targetId".to_string())?
                .to_string();
            (tid, false)
        } else {
            let mut conn = CdpConnection::connect(&browser_ws)
                .await
                .map_err(|e| e.to_string())?;
            let res = conn
                .command(
                    "Target.createTarget",
                    json!({ "url": initial_url.unwrap_or("about:blank") }),
                )
                .await
                .map_err(|e| e.to_string())?;
            let tid = res
                .get("targetId")
                .and_then(Value::as_str)
                .ok_or_else(|| "Target.createTarget 未返回 targetId".to_string())?
                .to_string();
            (tid, true)
        };

        let (origin, _) = browser_ws
            .split_once("/devtools/browser/")
            .ok_or_else(|| "浏览器连接地址格式异常".to_string())?;
        let page_ws = format!("{origin}/devtools/page/{target_id}");

        let (ws, early_frame) = page::connect_page_session(&page_ws, viewport).await?;
        let cancel = CancellationToken::new();
        let (cmd_tx, cmd_rx) = mpsc::channel(128);
        let sink = Arc::clone(&self.sink);
        let events_tx = self.events_tx.clone();
        let tid_clone = tab_id.clone();
        tokio::spawn(page::run_page_session(
            tid_clone,
            ws,
            sink,
            events_tx,
            cancel.clone(),
            cmd_rx,
        ));

        if let Some(frame_b64) = early_frame {
            page::push_screencast_frame(self.sink.as_ref(), tab_id, &frame_b64);
        }

        // 若为首个复用的 Target 且调用方传了非空 URL，发起初始导航。
        if is_first && let Some(url) = initial_url.filter(|u| !u.is_empty() && *u != "about:blank")
        {
            let (tx, rx) = oneshot::channel();
            let _ = cmd_tx
                .send(PageCommand::Cdp {
                    session_id: None,
                    method: "Page.navigate".into(),
                    params: json!({ "url": url }),
                    reply: tx,
                })
                .await;
            let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rx).await;
        }
        // 应用初始视口尺寸与 DPR。
        let (tx, _rx) = oneshot::channel();
        let _ = cmd_tx
            .send(PageCommand::SetDevice {
                width: viewport.0,
                height: viewport.1,
                scale_factor,
                reply: tx,
            })
            .await;

        let mut dup_target = None;
        {
            let mut guard = self.state.lock().await;
            if guard.tabs.contains_key(tab_id) {
                cancel.cancel();
                if owned_target {
                    dup_target = Some(target_id);
                }
            } else {
                guard.tabs.insert(
                    tab_id.clone(),
                    ExternalTabSession {
                        target_id,
                        owned_target,
                        cmd_tx,
                        cancel,
                    },
                );
            }
        }
        if let Some(target_id) = dup_target
            && let Ok(mut conn) = CdpConnection::connect(&browser_ws).await
        {
            let _ = conn
                .command("Target.closeTarget", json!({ "targetId": target_id }))
                .await;
        }
        Ok(())
    }

    async fn close_tab(&self, tab_id: &BrowserTabId) -> Result<(), String> {
        let (session, browser_ws) = {
            let mut guard = self.state.lock().await;
            (guard.tabs.remove(tab_id), guard.browser_ws.clone())
        };
        if let Some(sess) = session {
            sess.cancel.cancel();
            if sess.owned_target
                && let Ok(mut conn) = CdpConnection::connect(&browser_ws).await
            {
                let _ = conn
                    .command("Target.closeTarget", json!({ "targetId": sess.target_id }))
                    .await;
            }
        }
        Ok(())
    }

    async fn set_tab_visible(&self, tab_id: &BrowserTabId, visible: bool) -> Result<(), String> {
        let tx = self.sender_for(tab_id).await?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(PageCommand::SetVisible {
            visible,
            reply: reply_tx,
        })
        .await
        .map_err(|_| "浏览器页面会话已关闭".to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(5), reply_rx)
            .await
            .map_err(|_| "切换标签页可见性超时".to_string())?
            .map_err(|_| "浏览器页面会话已关闭".to_string())?
    }

    async fn resize_tab(
        &self,
        tab_id: &BrowserTabId,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), String> {
        let tx = self.sender_for(tab_id).await?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(PageCommand::SetDevice {
            width,
            height,
            scale_factor,
            reply: reply_tx,
        })
        .await
        .map_err(|_| "浏览器页面会话已关闭".to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(5), reply_rx)
            .await
            .map_err(|_| "调整视口大小超时".to_string())?
            .map_err(|_| "浏览器页面会话已关闭".to_string())?
    }

    async fn send_cdp(
        &self,
        tab_id: &BrowserTabId,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        self.send_cdp_session(tab_id, None, method, params).await
    }

    async fn send_cdp_session(
        &self,
        tab_id: &BrowserTabId,
        session_id: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        let tx = self.sender_for(tab_id).await?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(PageCommand::Cdp {
            session_id: session_id.map(str::to_string),
            method: method.to_string(),
            params,
            reply: reply_tx,
        })
        .await
        .map_err(|_| "浏览器页面会话已关闭".to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(20), reply_rx)
            .await
            .map_err(|_| format!("CDP {method} 响应超时"))?
            .map_err(|_| "浏览器页面会话已关闭".to_string())?
    }

    async fn dispatch_input(
        &self,
        tab_id: &BrowserTabId,
        event: BrowserInputEvent,
    ) -> Result<(), String> {
        let tx = self.sender_for(tab_id).await?;
        let (reply_tx, reply_rx) = oneshot::channel();
        tx.send(PageCommand::Input {
            event,
            reply: reply_tx,
        })
        .await
        .map_err(|_| "浏览器页面会话已关闭".to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(5), reply_rx)
            .await
            .map_err(|_| "输入事件发送超时".to_string())?
            .map_err(|_| "浏览器页面会话已关闭".to_string())?
    }

    async fn set_download_dir(&self, dir: &Path) -> Result<(), String> {
        let browser_ws = { self.state.lock().await.browser_ws.clone() };
        let mut conn = CdpConnection::connect(&browser_ws)
            .await
            .map_err(|e| format!("connect browser CDP for download dir failed: {e}"))?;
        conn.command(
            "Browser.setDownloadBehavior",
            json!({
                "behavior": "allowAndName",
                "downloadPath": dir.display().to_string(),
                "eventsEnabled": true
            }),
        )
        .await
        .map_err(|e| format!("Browser.setDownloadBehavior failed: {e}"))?;
        Ok(())
    }

    async fn shutdown(&self) {
        let mut guard = self.state.lock().await;
        for (_, sess) in guard.tabs.drain() {
            sess.cancel.cancel();
        }
        guard.process.take();
        super::clear_active_profile_if(&chrome::profile_dir());
    }
}
