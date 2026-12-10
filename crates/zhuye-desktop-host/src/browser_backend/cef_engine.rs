//! `CefSidecarEngine` —— 独立 `zhuye-browser-host` 子进程客户端（实现 [`BrowserEngine`]）。
//!
//! 通信架构：
//! - 通过本地 Unix Domain Socket（Unix）或回环端口/命名管道与 `zhuye-browser-host` 建连；
//! - 主通道收发 [`HostToSidecar`] / [`SidecarToHost`]（长度前缀 JSON 帧，支持 CDP 多路复用）；
//! - 像素帧经 [`FrameTransportHandle::MacIoSurface`]（Zero-Copy）或 [`FrameTransportHandle::ShmTripleBuffer`]
//!   （`ShmTripleBufferReader` mmap 三缓冲原始 BGRA8）零 JPEG 编码直推 GPUI。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::shm::{DEFAULT_SLOT_CAPACITY, ShmTripleBufferReader, ShmTripleBufferWriter};
use zhuye_browser_ipc::{
    BrowserEngineKind, BrowserTabId, FrameTransportHandle, HostToSidecar, IPC_PROTOCOL_VERSION,
    MAX_IPC_FRAME_BYTES, SidecarToHost, encode_ipc_message,
};

use super::engine::{BrowserEngine, EngineEvent};
use super::input::{BrowserInputEvent, to_ipc_payload};
use crate::HostPlatformSink;
use crate::domain::browser::frame::BrowserFramePayload;

type PendingCdpMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

struct SidecarInner {
    child: Option<Child>,
    shm_readers: HashMap<BrowserTabId, (ShmTripleBufferReader, u64, PathBuf)>,
    shm_dir: tempfile::TempDir,
    profile_dir: PathBuf,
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

/// 独立 CEF Sidecar 子进程客户端引擎。
pub struct CefSidecarEngine {
    write_tx: mpsc::Sender<Vec<u8>>,
    pending_cdp: PendingCdpMap,
    next_req_id: AtomicU64,
    cancel: CancellationToken,
    inner: Arc<Mutex<SidecarInner>>,
}

impl CefSidecarEngine {
    /// 启动 `zhuye-browser-host` 子进程、握手确认 `cef_active` 并建立零拷贝接收泵。
    pub async fn connect(
        sidecar_bin: PathBuf,
        cef_runtime_dir: PathBuf,
        sink: Arc<dyn HostPlatformSink>,
        events_tx: mpsc::UnboundedSender<EngineEvent>,
    ) -> Result<Self, String> {
        let shm_dir = tempfile::tempdir().map_err(|e| format!("创建 SHM 临时目录失败: {e}"))?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("绑定 Sidecar 本地控制监听失败: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("读取 Sidecar 监听端口失败: {e}"))?
            .port();
        let auth_token = uuid::Uuid::new_v4().to_string();

        let profile = super::cef_profile_dir();
        let _ = std::fs::create_dir_all(&profile);
        // 启动前清理旧端口文件，确保即使搭配已发布的 v0.1.0 Sidecar 也会写入本次新端口。
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));

        let mut cmd = Command::new(&sidecar_bin);
        cmd.arg("--connect")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--cef-dir")
            .arg(&cef_runtime_dir)
            .arg("--profile-dir")
            .arg(&profile)
            .env("ZHUYE_SIDECAR_TOKEN", &auth_token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(target_os = "linux")]
        {
            let prev = std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
            let mut paths = vec![cef_runtime_dir.clone()];
            paths.extend(std::env::split_paths(&prev));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("LD_LIBRARY_PATH", joined);
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动 zhuye-browser-host 失败: {e}"))?;

        let (mut stream, _) =
            tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept())
                .await
                .map_err(|_| {
                    let _ = child.kill();
                    "等待 zhuye-browser-host 握手连接超时".to_string()
                })?
                .map_err(|e| format!("接收 Sidecar 连接失败: {e}"))?;

        // 首帧校验令牌并等待 Ready 信号。
        let first = read_async_frame(&mut stream).await.inspect_err(|_| {
            let _ = child.kill();
        })?;
        let ready: SidecarToHost =
            serde_json::from_slice(&first).map_err(|e| format!("Sidecar Ready 帧解析失败: {e}"))?;
        match ready {
            SidecarToHost::Ready {
                protocol_version,
                cef_active: true,
                cdp_port,
                cdp_ws_path,
                ..
            } => {
                if protocol_version != IPC_PROTOCOL_VERSION {
                    let _ = child.kill();
                    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
                    return Err(format!(
                        "Sidecar IPC 协议版本不匹配（宿主 v{IPC_PROTOCOL_VERSION} != Sidecar v{protocol_version}），请升级内置浏览器扩展"
                    ));
                }
                if let Some(cdp) = cdp_port {
                    super::write_devtools_active_port(&profile, cdp, cdp_ws_path.as_deref());
                }
                super::set_active_profile_dir(Some(profile.clone()));
            }
            SidecarToHost::Ready {
                cef_active: false, ..
            } => {
                let _ = child.kill();
                return Err("Sidecar 报告 CEF 运行时未激活（未启用 cef-osr 或缺库）".to_string());
            }
            other => {
                let _ = child.kill();
                return Err(format!("Sidecar 首帧协议异常: {other:?}"));
            }
        }

        let (mut reader_half, mut writer_half) = stream.into_split();
        let (write_tx, mut write_rx) = mpsc::channel::<Vec<u8>>(256);
        let cancel = CancellationToken::new();
        let pending_cdp: PendingCdpMap = Arc::new(Mutex::new(HashMap::new()));
        let inner = Arc::new(Mutex::new(SidecarInner {
            child: Some(child),
            shm_readers: HashMap::new(),
            shm_dir,
            profile_dir: profile,
        }));

        // 写泵。
        let write_cancel = cancel.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = write_cancel.cancelled() => break,
                    pkt = write_rx.recv() => {
                        let Some(bytes) = pkt else { break; };
                        if writer_half.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });

        // 读泵：分发 FrameReady / CdpResponse / 状态事件。
        let read_cancel = cancel.clone();
        let pending_clone = Arc::clone(&pending_cdp);
        let inner_clone = Arc::clone(&inner);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = read_cancel.cancelled() => break,
                    res = read_async_frame(&mut reader_half) => {
                        let Ok(payload) = res else {
                            let _ = events_tx.send(EngineEvent::EngineFault {
                                tab_id: None,
                                message: "zhuye-browser-host 连接已断开".to_string(),
                            });
                            break;
                        };
                        let Ok(msg) = serde_json::from_slice::<SidecarToHost>(&payload) else {
                            continue;
                        };
                        dispatch_sidecar_msg(msg, &sink, &events_tx, &pending_clone, &inner_clone).await;
                    }
                }
            }
            read_cancel.cancel();
        });

        Ok(Self {
            write_tx,
            pending_cdp,
            next_req_id: AtomicU64::new(1),
            cancel,
            inner,
        })
    }

    async fn send_msg(&self, msg: &HostToSidecar) -> Result<(), String> {
        let frame = encode_ipc_message(msg).map_err(|e| format!("编码 Sidecar 指令失败: {e}"))?;
        self.write_tx
            .send(frame)
            .await
            .map_err(|_| "Sidecar 写入通道已关闭".to_string())
    }
}

async fn dispatch_sidecar_msg(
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
                    mach_port,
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
                        bytes: Arc::from(frame.bgra),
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

async fn read_async_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<Vec<u8>, String> {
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

#[async_trait]
impl BrowserEngine for CefSidecarEngine {
    fn kind(&self) -> BrowserEngineKind {
        BrowserEngineKind::CefOsr
    }

    async fn create_tab(
        &self,
        tab_id: &BrowserTabId,
        initial_url: Option<&str>,
        viewport: (u32, u32),
        scale_factor: f32,
    ) -> Result<(), String> {
        let shm_path = {
            let mut guard = self.inner.lock().await;
            let path = guard
                .shm_dir
                .path()
                .join(format!("{}.shm", tab_id.as_str()));
            // 先预初始化 SHM 文件确保读端可立即映射。
            let _writer = ShmTripleBufferWriter::create(&path, DEFAULT_SLOT_CAPACITY)
                .map_err(|e| format!("初始化标签页 SHM 环失败: {e}"))?;
            let reader = ShmTripleBufferReader::open(&path)
                .map_err(|e| format!("打开标签页 SHM 读端失败: {e}"))?;
            guard
                .shm_readers
                .insert(tab_id.clone(), (reader, 0, path.clone()));
            path
        };
        self.send_msg(&HostToSidecar::CreateTab {
            tab_id: tab_id.clone(),
            initial_url: initial_url.map(str::to_string),
            width: viewport.0,
            height: viewport.1,
            scale_factor,
            shm_path: Some(shm_path.display().to_string()),
        })
        .await
    }

    async fn close_tab(&self, tab_id: &BrowserTabId) -> Result<(), String> {
        {
            let mut guard = self.inner.lock().await;
            if let Some((_, _, path)) = guard.shm_readers.remove(tab_id) {
                let _ = std::fs::remove_file(path);
            }
        }
        self.send_msg(&HostToSidecar::CloseTab {
            tab_id: tab_id.clone(),
        })
        .await
    }

    async fn set_tab_visible(&self, tab_id: &BrowserTabId, visible: bool) -> Result<(), String> {
        self.send_msg(&HostToSidecar::SetVisible {
            tab_id: tab_id.clone(),
            visible,
        })
        .await
    }

    async fn resize_tab(
        &self,
        tab_id: &BrowserTabId,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), String> {
        self.send_msg(&HostToSidecar::Resize {
            tab_id: tab_id.clone(),
            width,
            height,
            scale_factor,
        })
        .await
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
        let req_id = self.next_req_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending_cdp.lock().await.insert(req_id, tx);
        if let Err(err) = self
            .send_msg(&HostToSidecar::CdpRequest {
                tab_id: tab_id.clone(),
                session_id: session_id.map(str::to_string),
                request_id: req_id,
                method: method.to_string(),
                params,
            })
            .await
        {
            self.pending_cdp.lock().await.remove(&req_id);
            return Err(err);
        }
        match tokio::time::timeout(std::time::Duration::from_secs(20), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("Sidecar CDP 通道已中断".to_string()),
            Err(_) => {
                self.pending_cdp.lock().await.remove(&req_id);
                Err(format!("Sidecar CDP {method} 响应超时"))
            }
        }
    }

    async fn dispatch_input(
        &self,
        tab_id: &BrowserTabId,
        event: BrowserInputEvent,
    ) -> Result<(), String> {
        self.send_msg(&HostToSidecar::Input {
            tab_id: tab_id.clone(),
            payload: to_ipc_payload(&event),
        })
        .await
    }

    async fn set_download_dir(&self, dir: &Path) -> Result<(), String> {
        self.send_msg(&HostToSidecar::SetDownloadDir {
            dir: dir.display().to_string(),
        })
        .await
    }

    async fn shutdown(&self) {
        let _ = self.send_msg(&HostToSidecar::Shutdown).await;
        self.cancel.cancel();
        let mut guard = self.inner.lock().await;
        if let Some(mut child) = guard.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        super::clear_active_profile_if(&guard.profile_dir);
        let _ = std::fs::remove_file(guard.profile_dir.join("DevToolsActivePort"));
    }
}
