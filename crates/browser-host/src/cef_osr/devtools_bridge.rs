//! CEF 客户端组合器、DevTools 消息直桥与加载/显示事件处理器。

use std::os::raw::c_int;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cef::rc::Rc as _;
use cef::{
    Browser, BrowserHost, CefString, Client, DevToolsMessageObserver, DialogHandler,
    DisplayHandler, DownloadHandler, Errorcode, Frame, ImplBrowser, ImplBrowserHost, ImplClient,
    ImplDevToolsMessageObserver, ImplDisplayHandler, ImplFrame, ImplLoadHandler, JsdialogHandler,
    LifeSpanHandler, LoadHandler, LogSeverity, Registration, RenderHandler, WrapClient,
    WrapDevToolsMessageObserver, WrapDisplayHandler, WrapLoadHandler, wrap_client,
    wrap_dev_tools_message_observer, wrap_display_handler, wrap_load_handler,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use zhuye_browser_ipc::{BrowserTabId, SidecarToHost};

use super::handlers::build_aux_handlers;
use super::render_handler::{TabRenderShared, build_render_handler};

/// 单个 CEF 标签页的生命周期共享状态（保存 `Browser`、`Registration` 与受控下载目录）。
pub struct TabClientState {
    /// 标签页 ID。
    pub tab_id: BrowserTabId,
    /// 回推宿主的 IPC 发送端。
    pub ipc_tx: UnboundedSender<SidecarToHost>,
    /// 共享受控下载目录。
    pub download_dir: Arc<Mutex<PathBuf>>,
    /// 渲染控制器句柄。
    pub render_shared: Arc<TabRenderShared>,
    /// 创建完成后的 CEF `Browser` 句柄。
    pub browser: Mutex<Option<Browser>>,
    /// 保持存活的 DevTools 消息观察者注册令牌。
    pub dev_tools_reg: Mutex<Option<Registration>>,
    url: Mutex<String>,
    title: Mutex<String>,
}

impl TabClientState {
    /// 构造标签页客户端状态。
    pub fn new(
        tab_id: BrowserTabId,
        initial_url: String,
        ipc_tx: UnboundedSender<SidecarToHost>,
        download_dir: Arc<Mutex<PathBuf>>,
        render_shared: Arc<TabRenderShared>,
    ) -> Arc<Self> {
        Arc::new(Self {
            tab_id,
            ipc_tx,
            download_dir,
            render_shared,
            browser: Mutex::new(None),
            dev_tools_reg: Mutex::new(None),
            url: Mutex::new(initial_url),
            title: Mutex::new(String::new()),
        })
    }

    fn emit_tab_state(&self, loading: bool, can_back: bool, can_fwd: bool) {
        let url = self
            .url
            .lock()
            .map_or_else(|_| String::new(), |g| g.clone());
        let title = self
            .title
            .lock()
            .map_or_else(|_| String::new(), |g| g.clone());
        let _ = self.ipc_tx.send(SidecarToHost::TabStateChanged {
            tab_id: self.tab_id.clone(),
            url,
            title,
            can_go_back: can_back,
            can_go_forward: can_fwd,
            loading,
        });
    }
}

wrap_dev_tools_message_observer! {
    struct ZhuyeDevToolsObserver {
        state: Arc<TabClientState>,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_message(
            &self,
            _browser: Option<&mut Browser>,
            message: Option<&[u8]>,
        ) -> c_int {
            let Some(bytes) = message else { return 0 };
            let Ok(v) = serde_json::from_slice::<Value>(bytes) else {
                return 0;
            };
            if let Some(req_id) = v.get("id").and_then(Value::as_u64) {
                if crate::session::is_internal_cdp_request_id(req_id) {
                    if let Some(err) = v.get("error") {
                        tracing::debug!(req_id, error = %err, "内部 CDP 指令返回错误（已拦截不回推宿主）");
                    }
                    return 1;
                }
                let err = v.get("error").map(|e| e.to_string());
                let result = if err.is_none() {
                    Some(v.get("result").cloned().unwrap_or(Value::Null))
                } else {
                    None
                };
                let _ = self.state.ipc_tx.send(SidecarToHost::CdpResponse {
                    tab_id: self.state.tab_id.clone(),
                    request_id: req_id,
                    result,
                    error: err,
                });
                return 1;
            }
            if let Some(method) = v.get("method").and_then(Value::as_str) {
                let session_id = v
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let params = v.get("params").cloned().unwrap_or(Value::Null);
                let _ = self.state.ipc_tx.send(SidecarToHost::CdpEvent {
                    tab_id: self.state.tab_id.clone(),
                    session_id,
                    method: method.to_string(),
                    params,
                });
                return 1;
            }
            0
        }
    }
}

wrap_load_handler! {
    struct ZhuyeLoadHandler {
        state: Arc<TabClientState>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            browser: Option<&mut Browser>,
            is_loading: c_int,
            can_go_back: c_int,
            can_go_forward: c_int,
        ) {
            if let Some(b) = browser
                && let Some(frame) = b.main_frame()
                && let Ok(mut g) = self.state.url.lock()
            {
                let u = CefString::from(&frame.url()).to_string();
                if !u.is_empty() {
                    *g = u;
                }
            }
            self.state
                .emit_tab_state(is_loading != 0, can_go_back != 0, can_go_forward != 0);
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if !frame.is_some_and(|f| f.is_main() != 0) {
                return;
            }
            let err_s = error_text.map(ToString::to_string).unwrap_or_default();
            let url_s = failed_url.map(ToString::to_string).unwrap_or_default();
            let _ = self.state.ipc_tx.send(SidecarToHost::CdpEvent {
                tab_id: self.state.tab_id.clone(),
                session_id: None,
                method: "Runtime.consoleAPICalled".into(),
                params: json!({
                    "type": "error",
                    "args": [{"type": "string", "value": format!("页面加载失败 ({error_code:?}): {err_s} [{url_s}]")}]
                }),
            });
        }
    }
}

wrap_display_handler! {
    struct ZhuyeDisplayHandler {
        state: Arc<TabClientState>,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|f| f.is_main() != 0)
                && let Some(u) = url.map(ToString::to_string)
                && let Ok(mut g) = self.state.url.lock()
            {
                *g = u;
            }
            let (loading, back, fwd) = browser
                .map(|b| (b.is_loading() != 0, b.can_go_back() != 0, b.can_go_forward() != 0))
                .unwrap_or((false, false, false));
            self.state.emit_tab_state(loading, back, fwd);
        }

        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(t) = title.map(ToString::to_string)
                && let Ok(mut g) = self.state.title.lock()
            {
                *g = t;
            }
            let (loading, back, fwd) = browser
                .map(|b| (b.is_loading() != 0, b.can_go_back() != 0, b.can_go_forward() != 0))
                .unwrap_or((false, false, false));
            self.state.emit_tab_state(loading, back, fwd);
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            level: LogSeverity,
            message: Option<&CefString>,
            source: Option<&CefString>,
            line: c_int,
        ) -> c_int {
            let level_str = if level == LogSeverity::ERROR || level == LogSeverity::FATAL {
                "error"
            } else if level == LogSeverity::WARNING {
                "warning"
            } else {
                "log"
            };
            let msg = message.map(ToString::to_string).unwrap_or_default();
            let src = source.map(ToString::to_string).unwrap_or_default();
            let _ = self.state.ipc_tx.send(SidecarToHost::CdpEvent {
                tab_id: self.state.tab_id.clone(),
                session_id: None,
                method: "Runtime.consoleAPICalled".into(),
                params: json!({
                    "type": level_str,
                    "args": [{"type": "string", "value": msg}],
                    "stackTrace": { "callFrames": [{"url": src, "lineNumber": line.saturating_sub(1)}] }
                }),
            });
            0
        }
    }
}

wrap_client! {
    struct ZhuyeClient {
        render_handler: RenderHandler,
        load_handler: LoadHandler,
        display_handler: DisplayHandler,
        download_handler: DownloadHandler,
        dialog_handler: DialogHandler,
        jsdialog_handler: JsdialogHandler,
        life_span_handler: LifeSpanHandler,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> { Some(self.render_handler.clone()) }
        fn load_handler(&self) -> Option<LoadHandler> { Some(self.load_handler.clone()) }
        fn display_handler(&self) -> Option<DisplayHandler> { Some(self.display_handler.clone()) }
        fn download_handler(&self) -> Option<DownloadHandler> { Some(self.download_handler.clone()) }
        fn dialog_handler(&self) -> Option<DialogHandler> { Some(self.dialog_handler.clone()) }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> { Some(self.jsdialog_handler.clone()) }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> { Some(self.life_span_handler.clone()) }
    }
}

/// 为标签页构造完整挂载全部回调处理器的 CEF [`Client`]。
pub fn build_tab_client(state: Arc<TabClientState>) -> Client {
    let (dl, dlg, js, ls) = build_aux_handlers(&state);
    ZhuyeClient::new(
        build_render_handler(Arc::clone(&state.render_shared)),
        ZhuyeLoadHandler::new(Arc::clone(&state)),
        ZhuyeDisplayHandler::new(state),
        dl,
        dlg,
        js,
        ls,
    )
}

/// 挂载 [`ZhuyeDevToolsObserver`] 并启用跨域 OOPIF 扁平路由及诊断域监听。
pub fn attach_devtools_observer(state: &Arc<TabClientState>, host: &BrowserHost) {
    let mut observer = ZhuyeDevToolsObserver::new(Arc::clone(state));
    let reg = host.add_dev_tools_message_observer(Some(&mut observer));
    if let Ok(mut g) = state.dev_tools_reg.lock() {
        *g = reg;
    }
    for (idx, (method, params)) in [
        (
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }),
        ),
        ("Page.enable", json!({})),
        ("Runtime.enable", json!({})),
        ("Network.enable", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let pkt = json!({
            "id": 9_900_000u64 + idx as u64,
            "method": method,
            "params": params
        });
        host.send_dev_tools_message(Some(pkt.to_string().as_bytes()));
    }
}
