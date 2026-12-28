//! CEF 下载重定向、受控文件选择器拦截、JS 弹窗防死锁与新窗弹窗转标签页处理器。

use std::os::raw::c_int;
use std::path::{Component, Path};
use std::sync::Arc;

use cef::rc::Rc as _;
use cef::{
    BeforeDownloadCallback, Browser, BrowserHost, BrowserSettings, CefString, CefStringList,
    Client, DialogHandler, DictionaryValue, DownloadHandler, DownloadItem, DownloadItemCallback,
    FileDialogCallback, FileDialogMode, Frame, ImplBeforeDownloadCallback, ImplBrowser,
    ImplDialogHandler, ImplDownloadHandler, ImplDownloadItem, ImplFileDialogCallback,
    ImplJsdialogCallback, ImplJsdialogHandler, ImplLifeSpanHandler, JsdialogCallback,
    JsdialogHandler, JsdialogType, LifeSpanHandler, PopupFeatures, WindowInfo,
    WindowOpenDisposition, WrapDialogHandler, WrapDownloadHandler, WrapJsdialogHandler,
    WrapLifeSpanHandler, wrap_dialog_handler, wrap_download_handler, wrap_jsdialog_handler,
    wrap_life_span_handler,
};
use serde_json::json;
use zhuye_browser_ipc::{DownloadItem as IpcDownloadItem, SidecarToHost};

use super::devtools_bridge::{TabClientState, attach_devtools_observer};

wrap_download_handler! {
    // 强制下载落盘至宿主受控下载目录并实时上报进度。
    struct ZhuyeDownloadHandler {
        state: Arc<TabClientState>,
    }

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> c_int {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> c_int {
            // 修复原因/依据：锁中毒时不得回退到共享 /tmp 并对其 chmod 0o700，否则会破坏系统临时目录权限。
            let dir = self
                .state
                .download_dir
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let _ = std::fs::create_dir_all(&dir);
            #[cfg(unix)]
            if dir != std::env::temp_dir() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }
            let raw_name = suggested_name
                .map(ToString::to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "download.bin".to_string());
            let dest = dir.join(sanitize_leaf(&raw_name));
            if let Some(item) = download_item {
                emit_download_progress(&self.state, item, &dest.to_string_lossy(), "in_progress");
            }
            if let Some(cb) = callback {
                let path_s = CefString::from(dest.to_string_lossy().as_ref());
                cb.cont(Some(&path_s), 0);
            }
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            _callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            let save = CefString::from(&item.full_path()).to_string();
            let st = if item.is_complete() != 0 {
                "completed"
            } else if item.is_canceled() != 0 || item.is_interrupted() != 0 {
                "cancelled"
            } else {
                "in_progress"
            };
            emit_download_progress(&self.state, item, &save, st);
        }
    }
}

wrap_dialog_handler! {
    // 拦截原生 OS 文件选择器弹窗，转为受控 IPC 请求通知宿主。
    struct ZhuyeDialogHandler {
        state: Arc<TabClientState>,
    }

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_file_path: Option<&CefString>,
            accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> c_int {
            if let Some(cb) = callback {
                cb.cancel();
            }
            let filters: Vec<String> = accept_filters
                .map(|list| list.clone().into_iter().collect())
                .unwrap_or_default();
            let mode_s = format!("{mode:?}").to_ascii_lowercase();
            let _ = self.state.ipc_tx.try_send(SidecarToHost::FileChooserRequested {
                tab_id: self.state.tab_id.clone(),
                mode: mode_s,
                accept_filters: filters,
            });
            1
        }
    }
}

wrap_jsdialog_handler! {
    // 接管 `alert`/`confirm`/`prompt`/`beforeunload` 防止离屏 OSR 线程死锁。
    struct ZhuyeJsdialogHandler {
        state: Arc<TabClientState>,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            _default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            suppress_message: Option<&mut c_int>,
        ) -> c_int {
            let kind = if dialog_type == JsdialogType::CONFIRM {
                "confirm"
            } else if dialog_type == JsdialogType::PROMPT {
                "prompt"
            } else {
                "alert"
            };
            let _ = self.state.ipc_tx.try_send(SidecarToHost::CdpEvent {
                tab_id: self.state.tab_id.clone(),
                session_id: None,
                method: "Page.javascriptDialogOpening".into(),
                params: json!({
                    "type": kind,
                    "url": origin_url.map(ToString::to_string).unwrap_or_default(),
                    "message": message_text.map(ToString::to_string).unwrap_or_default(),
                }),
            });
            if let Some(s) = suppress_message {
                *s = 0;
            }
            // 对话框安全策略：`confirm` / `prompt` 默认拒绝，仅通知 CDP 观察者；`alert` 允许关闭。
            let accept = if dialog_type == JsdialogType::ALERT { 1 } else { 0 };
            if let Some(cb) = callback {
                cb.cont(accept, None);
            }
            1
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            message_text: Option<&CefString>,
            is_reload: c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> c_int {
            let _ = self.state.ipc_tx.try_send(SidecarToHost::CdpEvent {
                tab_id: self.state.tab_id.clone(),
                session_id: None,
                method: "Page.javascriptDialogOpening".into(),
                params: json!({
                    "type": "beforeunload",
                    "isReload": is_reload != 0,
                    "message": message_text.map(ToString::to_string).unwrap_or_default(),
                }),
            });
            if let Some(cb) = callback {
                cb.cont(1, None);
            }
            1
        }
    }
}

wrap_life_span_handler! {
    // 拦截未受控原生弹窗并附着 DevTools 观察者。
    struct ZhuyeLifeSpanHandler {
        state: Arc<TabClientState>,
    }

    impl LifeSpanHandler {
        #[allow(clippy::too_many_arguments)]
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            let url = target_url.map(ToString::to_string).unwrap_or_default();
            if !url.is_empty() {
                let _ = self.state.ipc_tx.try_send(SidecarToHost::CdpEvent {
                    tab_id: self.state.tab_id.clone(),
                    session_id: None,
                    method: "Target.targetCreated".into(),
                    params: json!({ "targetInfo": { "type": "popup_request", "url": url } }),
                });
            }
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(b) = browser else { return };
            if let Ok(mut g) = self.state.browser.lock() {
                *g = Some(b.clone());
            }
            if let Some(host) = b.host() {
                let h: &BrowserHost = &host;
                attach_devtools_observer(&self.state, h);
            }
        }
    }
}

/// 构造下载、对话框、JS 弹窗与生命周期处理器元组。
pub fn build_aux_handlers(
    state: &Arc<TabClientState>,
) -> (
    DownloadHandler,
    DialogHandler,
    JsdialogHandler,
    LifeSpanHandler,
) {
    (
        ZhuyeDownloadHandler::new(Arc::clone(state)),
        ZhuyeDialogHandler::new(Arc::clone(state)),
        ZhuyeJsdialogHandler::new(Arc::clone(state)),
        ZhuyeLifeSpanHandler::new(Arc::clone(state)),
    )
}

fn emit_download_progress(
    state: &TabClientState,
    item: &DownloadItem,
    save_path: &str,
    dl_state: &str,
) {
    let total = item.total_bytes();
    let total_opt = (total > 0).then_some(total as u64);
    let url = CefString::from(&item.url()).to_string();
    let suggested = CefString::from(&item.suggested_file_name()).to_string();
    let filename = if suggested.is_empty() {
        Path::new(save_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("download.bin")
            .to_string()
    } else {
        suggested
    };
    let _ = state.ipc_tx.try_send(SidecarToHost::DownloadUpdated {
        item: IpcDownloadItem {
            id: item.id().to_string(),
            tab_id: state.tab_id.clone(),
            filename,
            url,
            save_path: save_path.to_string(),
            received_bytes: item.received_bytes().max(0) as u64,
            total_bytes: total_opt,
            state: dl_state.to_string(),
        },
    });
}

fn sanitize_leaf(raw: &str) -> String {
    let leaf = Path::new(raw)
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .next_back()
        .unwrap_or("download.bin");
    let clean: String = leaf
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | '\0' | ':'))
        .collect();
    if clean.trim().is_empty() {
        "download.bin".to_string()
    } else {
        clean.trim().to_string()
    }
}
