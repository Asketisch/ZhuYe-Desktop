//! `CefSidecarEngine` IPC 异步读帧与消息分发辅助模块（由 `cef_engine.rs` 拆出，守 500 行预算）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, mpsc, oneshot};
use zhuye_browser_ipc::shm::ShmTripleBufferReader;
use zhuye_browser_ipc::{BrowserTabId, FrameTransportHandle, MAX_IPC_FRAME_BYTES, SidecarToHost};

use crate::HostPlatformSink;
use crate::browser_backend::engine::EngineEvent;
use crate::domain::browser::frame::BrowserFramePayload;

pub(in crate::browser_backend) type PendingCdpMap =
    Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub(in crate::browser_backend) struct SidecarInner {
    pub(in crate::browser_backend) child: Option<std::process::Child>,
    pub(in crate::browser_backend) shm_readers:
        HashMap<BrowserTabId, (ShmTripleBufferReader, u64, PathBuf)>,
    pub(in crate::browser_backend) shm_dir: tempfile::TempDir,
    pub(in crate::browser_backend) profile_dir: PathBuf,
    #[cfg(target_os = "macos")]
    pub(in crate::browser_backend) mach_rx: Option<super::mach_surface::MachSurfaceRx>,
}

impl Drop for SidecarInner {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        crate::browser_backend::clear_active_profile_if(&self.profile_dir);
        let _ = std::fs::remove_file(self.profile_dir.join("DevToolsActivePort"));
    }
}

pub(in crate::browser_backend) async fn dispatch_sidecar_msg(
    msg: SidecarToHost,
    sink: &Arc<dyn HostPlatformSink>,
    events_tx: &mpsc::Sender<EngineEvent>,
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
            FrameTransportHandle::ShmTripleBuffer { shm_path, seq } => {
                let frame_payload = {
                    let mut guard = inner.lock().await;
                    let shm_root = guard.shm_dir.path().canonicalize().ok();
                    let Some((reader, last_seq, current_path)) = guard.shm_readers.get_mut(&tab_id)
                    else {
                        return;
                    };
                    if current_path.as_os_str() != std::ffi::OsStr::new(&shm_path) {
                        // 修复原因/依据：防止不可信 Sidecar 通过FrameReady 传入任意路径或符号链接诱使宿主 mmap。
                        let candidate = PathBuf::from(&shm_path);
                        let canonical = shm_root.as_ref().and_then(|root| {
                            let is_regular = std::fs::symlink_metadata(&candidate)
                                .is_ok_and(|m| m.file_type().is_file());
                            if !is_regular {
                                return None;
                            }
                            let c = candidate.canonicalize().ok()?;
                            c.starts_with(root).then_some(c)
                        });
                        let Some(safe_path) = canonical else {
                            tracing::warn!(path = %shm_path, "拒绝重开越界或非普通文件 SHM 路径");
                            return;
                        };
                        if let Ok(new_reader) = ShmTripleBufferReader::open(&safe_path) {
                            *reader = new_reader;
                            *current_path = safe_path;
                            *last_seq = 0;
                        }
                    }
                    reader
                        .read_if_newer((*last_seq).min(seq.saturating_sub(1)))
                        .map(|frame| {
                            *last_seq = frame.seq;
                            BrowserFramePayload::RawBgra {
                                tab_id,
                                width: frame.width,
                                height: frame.height,
                                scale_factor: frame.scale_factor,
                                bytes: Arc::new(frame.bgra),
                            }
                        })
                };
                // 修复原因/依据：释放 SidecarInner 锁后再投递帧给 UI sink，避免回调重入或 UI 投递慢阻塞控制命令。
                if let Some(payload) = frame_payload {
                    sink.emit_browser_frame_v2(payload);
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
            let _ = events_tx.try_send(EngineEvent::TabStateChanged {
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
            let _ = events_tx.try_send(EngineEvent::DownloadUpdated { item });
        }
        SidecarToHost::Error { tab_id, message } => {
            let _ = events_tx.try_send(EngineEvent::EngineFault { tab_id, message });
        }
        SidecarToHost::CdpEvent {
            tab_id,
            session_id,
            method,
            params,
        } => {
            for ev in crate::browser_backend::cdp_diagnostics::parse_cdp_events(
                &tab_id,
                session_id.as_deref(),
                &method,
                &params,
            ) {
                let _ = events_tx.try_send(ev);
            }
        }
        SidecarToHost::ImeBoundsChanged {
            tab_id,
            x,
            y,
            width,
            height,
        } => {
            let _ = events_tx.try_send(EngineEvent::ImeBoundsChanged {
                tab_id,
                x,
                y,
                width,
                height,
            });
        }
        SidecarToHost::Ready { .. }
        | SidecarToHost::FileChooserRequested { .. }
        | SidecarToHost::Pong { .. } => {}
    }
}

pub(in crate::browser_backend) async fn read_async_frame<R: AsyncReadExt + Unpin>(
    reader: &mut R,
) -> Result<Vec<u8>, String> {
    read_async_frame_bounded(reader, MAX_IPC_FRAME_BYTES).await
}

pub(in crate::browser_backend) async fn read_async_frame_bounded<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("读取 Sidecar 帧长度失败: {e}"))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > max_bytes {
        return Err(format!("Sidecar 帧长度非法: {len} (上限 {max_bytes})"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| format!("读取 Sidecar 帧体失败: {e}"))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::Mutex as StdMutex;

    use zhuye_browser_ipc::shm::ShmTripleBufferWriter;

    use super::*;
    use crate::runtime::BoxFuture;

    #[derive(Default)]
    struct FrameSink {
        frames: StdMutex<Vec<(BrowserTabId, u32, u32)>>,
    }

    impl HostPlatformSink for FrameSink {
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn emit_agent_event(&self, _event: zhuye_protocol::Event) {}
        fn emit_browser_frame(&self, _base64_jpeg: &str) {}
        fn prefers_binary_browser_frames(&self) -> bool {
            true
        }
        fn emit_browser_frame_v2(&self, frame: BrowserFramePayload) {
            if let BrowserFramePayload::RawBgra {
                tab_id,
                width,
                height,
                ..
            } = frame
            {
                self.frames.lock().unwrap().push((tab_id, width, height));
            }
        }
        fn emit_browser_state(&self, _snapshot: crate::domain::browser::BrowserWorkbenchSnapshot) {}
        fn spawn_task(&self, fut: BoxFuture) {
            tokio::spawn(fut);
        }
    }

    #[tokio::test]
    async fn dispatch_sidecar_reopens_grown_shm_and_forwards_ime_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let initial_path = dir.path().join("tab-1.shm");
        let mut writer = ShmTripleBufferWriter::create(&initial_path, 4096).unwrap();
        let reader = ShmTripleBufferReader::open(&initial_path).unwrap();

        let mut shm_readers = HashMap::new();
        let tid = BrowserTabId::new("tab-1");
        shm_readers.insert(tid.clone(), (reader, 0u64, initial_path));

        let inner = Arc::new(Mutex::new(SidecarInner {
            child: None,
            shm_readers,
            shm_dir: dir,
            profile_dir: std::env::temp_dir().join("zhuye-cef-ipc-test"),
            #[cfg(target_os = "macos")]
            mach_rx: None,
        }));
        let frame_sink = Arc::new(FrameSink::default());
        let sink: Arc<dyn HostPlatformSink> = frame_sink.clone();
        let (events_tx, mut events_rx) = mpsc::channel(32);
        let pending_cdp: PendingCdpMap = Arc::new(Mutex::new(HashMap::new()));

        let hi_res = vec![0x22u8; 64 * 64 * 4];
        let seq = writer.grow_and_write_bgra(64, 64, 2.0, &hi_res).unwrap();
        let new_path = writer.path().to_string_lossy().into_owned();
        dispatch_sidecar_msg(
            SidecarToHost::FrameReady {
                tab_id: tid.clone(),
                width: 64,
                height: 64,
                scale_factor: 2.0,
                transport: FrameTransportHandle::ShmTripleBuffer {
                    shm_path: new_path,
                    seq,
                },
            },
            &sink,
            &events_tx,
            &pending_cdp,
            &inner,
        )
        .await;
        assert_eq!(
            *frame_sink.frames.lock().unwrap(),
            vec![(tid.clone(), 64, 64)]
        );

        dispatch_sidecar_msg(
            SidecarToHost::ImeBoundsChanged {
                tab_id: tid.clone(),
                x: 120.0,
                y: 240.0,
                width: 14.0,
                height: 18.0,
            },
            &sink,
            &events_tx,
            &pending_cdp,
            &inner,
        )
        .await;
        assert!(matches!(
            events_rx.recv().await,
            Some(EngineEvent::ImeBoundsChanged { tab_id, x, y, width, height })
                if tab_id == tid && (x - 120.0).abs() < 0.01 && (y - 240.0).abs() < 0.01 && (width - 14.0).abs() < 0.01 && (height - 18.0).abs() < 0.01
        ));
    }
}
