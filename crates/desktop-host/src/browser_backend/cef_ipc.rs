//! `CefSidecarEngine` IPC 异步读帧与消息分发辅助模块（由 `cef_engine.rs` 拆出，守 500 行预算）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, mpsc, oneshot};
use zhuye_browser_ipc::shm::ShmTripleBufferReader;
use zhuye_browser_ipc::{BrowserTabId, FrameTransportHandle, MAX_IPC_FRAME_BYTES, SidecarToHost};

use super::engine::EngineEvent;
use crate::HostPlatformSink;
use crate::domain::browser::frame::BrowserFramePayload;

pub(super) type PendingCdpMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub(super) struct SidecarInner {
    pub(super) child: Option<std::process::Child>,
    pub(super) shm_readers: HashMap<BrowserTabId, (ShmTripleBufferReader, u64, PathBuf)>,
    pub(super) shm_dir: tempfile::TempDir,
    pub(super) profile_dir: PathBuf,
}

impl Drop for SidecarInner {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        super::clear_active_profile_if(&self.profile_dir);
        let _ = std::fs::remove_file(self.profile_dir.join("DevToolsActivePort"));
    }
}

pub(super) async fn dispatch_sidecar_msg(
    msg: SidecarToHost,
    sink: &Arc<dyn HostPlatformSink>,
    events_tx: &mpsc::UnboundedSender<EngineEvent>,
    pending_cdp: &PendingCdpMap,
    inner: &Arc<Mutex<SidecarInner>>,
) {
    match msg {
        SidecarToHost::FrameReady {
            tab_id,
            width,
            height,
            scale_factor,
            transport,
        } => match transport {
            FrameTransportHandle::MacIoSurface { mach_port } => {
                #[cfg(target_os = "macos")]
                sink.emit_browser_frame_v2(BrowserFramePayload::MacIoSurface {
                    tab_id,
                    mach_port: crate::domain::browser::frame::OwnedMachPort::new(mach_port),
                    width,
                    height,
                    scale_factor,
                });
                #[cfg(not(target_os = "macos"))]
                let _ = (tab_id, mach_port, width, height, scale_factor, sink);
            }
            FrameTransportHandle::ShmTripleBuffer { seq, .. } => {
                let mut guard = inner.lock().await;
                if let Some((reader, last_seq, _)) = guard.shm_readers.get_mut(&tab_id)
                    && let Some(frame) =
                        reader.read_if_newer((*last_seq).min(seq.saturating_sub(1)))
                {
                    *last_seq = frame.seq;
                    sink.emit_browser_frame_v2(BrowserFramePayload::RawBgra {
                        tab_id,
                        width: frame.width,
                        height: frame.height,
                        scale_factor: frame.scale_factor,
                        bytes: Arc::new(frame.bgra),
                    });
                }
            }
        },
        SidecarToHost::TabStateChanged {
            tab_id,
            url,
            title,
            can_go_back,
            can_go_forward,
            loading,
        } => {
            let _ = events_tx.send(EngineEvent::TabStateChanged {
                tab_id,
                url: Some(url),
                title: Some(title),
                can_go_back: Some(can_go_back),
                can_go_forward: Some(can_go_forward),
                loading: Some(loading),
            });
        }
        SidecarToHost::CdpResponse {
            request_id,
            result,
            error,
            ..
        } => {
            if let Some(tx) = pending_cdp.lock().await.remove(&request_id) {
                let outcome = match error {
                    Some(err) => Err(err),
                    None => Ok(result.unwrap_or(Value::Null)),
                };
                let _ = tx.send(outcome);
            }
        }
        SidecarToHost::DownloadUpdated { item } => {
            let _ = events_tx.send(EngineEvent::DownloadUpdated { item });
        }
        SidecarToHost::Error { tab_id, message } => {
            let _ = events_tx.send(EngineEvent::EngineFault { tab_id, message });
        }
        SidecarToHost::CdpEvent {
            tab_id,
            session_id,
            method,
            params,
        } => {
            for ev in super::cdp_diagnostics::parse_cdp_events(
                &tab_id,
                session_id.as_deref(),
                &method,
                &params,
            ) {
                let _ = events_tx.send(ev);
            }
        }
        _ => {}
    }
}

pub(super) async fn read_async_frame<R: AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("读取 Sidecar 帧长度失败: {e}"))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(format!("Sidecar 帧长度非法: {len}"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| format!("读取 Sidecar 帧体失败: {e}"))?;
    Ok(buf)
}
