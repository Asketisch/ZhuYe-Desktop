//! Sidecar 标签页状态机与共享内存帧写入会话。

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::json;
use zhuye_browser_ipc::shm::{DEFAULT_SLOT_CAPACITY, ShmTripleBufferWriter};
use zhuye_browser_ipc::{
    BrowserInputPayload, BrowserTabId, FrameTransportHandle, HostToSidecar, IPC_PROTOCOL_VERSION,
    SidecarToHost,
};

struct TabEntry {
    url: String,
    title: String,
    width: u32,
    height: u32,
    scale_factor: f32,
    visible: bool,
    shm_writer: Option<ShmTripleBufferWriter>,
    shm_path: Option<String>,
    frame_seq: u64,
    last_click: Option<(f64, f64)>,
}

/// 判断 CDP `id` 是否属于 Sidecar 内部注入指令（`Target.setAutoAttach` / `Emulation.setPageScaleFactor` 等），
/// 拦截其响应避免污染宿主 CDP 请求通道。
pub fn is_internal_cdp_request_id(req_id: u64) -> bool {
    req_id == 9_000_001 || (9_900_000..9_901_000).contains(&req_id)
}

/// Sidecar 控制会话状态（管理全部标签页、`ShmTripleBufferWriter` 与测试图案 / CEF 帧回推）。
pub struct SidecarSession {
    /// 是否激活真实/模拟引擎（`false` 时报告未激活以便宿主平滑回退）。
    active: bool,
    /// 测试图案模式（在未链接二进制 CEF OSR 时生成真实 BGRA8 写入 SHM，供端到端验证）。
    test_pattern: bool,
    download_dir: Option<PathBuf>,
    tabs: HashMap<BrowserTabId, TabEntry>,
}

impl SidecarSession {
    /// 创建 Sidecar 控制会话。
    pub fn new(active: bool, test_pattern: bool) -> Self {
        Self {
            active,
            test_pattern,
            download_dir: None,
            tabs: HashMap::new(),
        }
    }

    /// 构造初始握手 `Ready` 事件。
    pub fn ready_event(&self, engine_version: Option<String>) -> SidecarToHost {
        let auth_token = std::env::var("ZHUYE_SIDECAR_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        SidecarToHost::Ready {
            protocol_version: IPC_PROTOCOL_VERSION,
            cef_active: self.active,
            cdp_port: None,
            cdp_ws_path: None,
            engine_version,
            auth_token,
        }
    }

    /// 处理一条来自宿主的 [`HostToSidecar`] 指令并返回待回推的零个或多个 [`SidecarToHost`] 事件。
    /// 返回的第二个布尔值表示是否应当退出 Sidecar 主循环（`Shutdown`）。
    pub fn handle_command(&mut self, cmd: HostToSidecar) -> (Vec<SidecarToHost>, bool) {
        let mut out = Vec::new();
        match cmd {
            HostToSidecar::CreateTab {
                tab_id,
                initial_url,
                width,
                height,
                scale_factor,
                shm_path,
                tab_slot: _,
            } => {
                let url = initial_url.unwrap_or_else(|| "about:blank".to_string());
                let writer = shm_path.as_deref().and_then(|p| {
                    ShmTripleBufferWriter::open_or_create(p, DEFAULT_SLOT_CAPACITY).ok()
                });
                let entry = TabEntry {
                    url: url.clone(),
                    title: url.clone(),
                    width: width.max(1),
                    height: height.max(1),
                    scale_factor: scale_factor.max(1.0),
                    visible: true,
                    shm_writer: writer,
                    shm_path,
                    frame_seq: 0,
                    last_click: None,
                };
                self.tabs.insert(tab_id.clone(), entry);
                out.push(SidecarToHost::TabStateChanged {
                    tab_id: tab_id.clone(),
                    url,
                    title: "ZhuYe Browser".to_string(),
                    can_go_back: false,
                    can_go_forward: false,
                    loading: false,
                });
                if self.test_pattern
                    && let Some(ev) = self.emit_test_frame(&tab_id)
                {
                    out.push(ev);
                }
            }
            HostToSidecar::CloseTab { tab_id } => {
                self.tabs.remove(&tab_id);
            }
            HostToSidecar::SetVisible { tab_id, visible } => {
                if let Some(tab) = self.tabs.get_mut(&tab_id) {
                    tab.visible = visible;
                }
                if visible
                    && self.test_pattern
                    && let Some(ev) = self.emit_test_frame(&tab_id)
                {
                    out.push(ev);
                }
            }
            HostToSidecar::Resize {
                tab_id,
                width,
                height,
                scale_factor,
            } => {
                if let Some(tab) = self.tabs.get_mut(&tab_id) {
                    tab.width = width.max(1);
                    tab.height = height.max(1);
                    tab.scale_factor = scale_factor.max(1.0);
                }
                if self.test_pattern
                    && let Some(ev) = self.emit_test_frame(&tab_id)
                {
                    out.push(ev);
                }
            }
            HostToSidecar::Input { tab_id, payload } => {
                if let Some(tab) = self.tabs.get_mut(&tab_id)
                    && let BrowserInputPayload::MouseDown { x, y, .. } = &payload
                {
                    tab.last_click = Some((*x, *y));
                }
                if self.test_pattern
                    && let Some(ev) = self.emit_test_frame(&tab_id)
                {
                    out.push(ev);
                }
            }
            HostToSidecar::CdpRequest {
                tab_id,
                session_id: _,
                request_id,
                method,
                params,
            } => {
                let (result, error) = self.handle_local_cdp(&tab_id, &method, &params, &mut out);
                out.push(SidecarToHost::CdpResponse {
                    tab_id,
                    request_id,
                    result,
                    error,
                });
            }
            HostToSidecar::SetDownloadDir { dir } => {
                self.download_dir = Some(PathBuf::from(dir));
            }
            HostToSidecar::Ping { seq } => {
                out.push(SidecarToHost::Pong { seq });
            }
            HostToSidecar::Shutdown => return (out, true),
        }
        (out, false)
    }

    fn handle_local_cdp(
        &mut self,
        tab_id: &BrowserTabId,
        method: &str,
        params: &serde_json::Value,
        out: &mut Vec<SidecarToHost>,
    ) -> (Option<serde_json::Value>, Option<String>) {
        let Some(tab) = self.tabs.get_mut(tab_id) else {
            return (None, Some(format!("标签页不存在: {tab_id}")));
        };
        match method {
            "Page.navigate" => {
                let url = params
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("about:blank")
                    .to_string();
                tab.url = url.clone();
                tab.title = format!("Sidecar: {url}");
                out.push(SidecarToHost::TabStateChanged {
                    tab_id: tab_id.clone(),
                    url,
                    title: tab.title.clone(),
                    can_go_back: true,
                    can_go_forward: false,
                    loading: false,
                });
                (Some(json!({"frameId": "main"})), None)
            }
            "Page.reload" => (Some(json!({})), None),
            "Runtime.evaluate" => {
                let expr = params
                    .get("expression")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if expr.contains("document.title") {
                    (Some(json!({"result": {"value": tab.title}})), None)
                } else if expr.contains("window.location.href") {
                    (Some(json!({"result": {"value": tab.url}})), None)
                } else {
                    (Some(json!({"result": {"value": true}})), None)
                }
            }
            _ => (Some(json!({})), None),
        }
    }

    fn emit_test_frame(&mut self, tab_id: &BrowserTabId) -> Option<SidecarToHost> {
        let tab = self.tabs.get_mut(tab_id)?;
        if !tab.visible {
            return None;
        }
        tab.shm_path.as_ref()?;
        let writer = tab.shm_writer.as_mut()?;
        let w = tab.width.min(640);
        let h = tab.height.min(480);
        let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
        for (idx, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (idx as u32) % w;
            let y = (idx as u32) / w;
            px[0] = ((x + tab.frame_seq as u32 * 7) & 0xff) as u8; // B
            px[1] = ((y * 2) & 0xff) as u8; // G
            px[2] = 0x28; // R
            px[3] = 0xff; // A
        }
        let seq = writer
            .grow_and_write_bgra(w, h, tab.scale_factor, &bgra)
            .ok()?;
        let path = writer.path().to_string_lossy().into_owned();
        tab.shm_path = Some(path.clone());
        tab.frame_seq = seq;
        Some(SidecarToHost::FrameReady {
            tab_id: tab_id.clone(),
            width: w,
            height: h,
            scale_factor: tab.scale_factor,
            transport: FrameTransportHandle::ShmTripleBuffer {
                shm_path: path,
                seq,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::is_internal_cdp_request_id;

    #[test]
    fn filters_internal_cdp_request_ids_only() {
        assert!(is_internal_cdp_request_id(9_000_001));
        assert!(is_internal_cdp_request_id(9_900_000));
        assert!(is_internal_cdp_request_id(9_900_003));
        assert!(!is_internal_cdp_request_id(1));
        assert!(!is_internal_cdp_request_id(9_899_999));
        assert!(!is_internal_cdp_request_id(9_901_000));
    }
}
