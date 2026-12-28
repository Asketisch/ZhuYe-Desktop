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
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::shm::{DEFAULT_SLOT_CAPACITY, ShmTripleBufferReader, ShmTripleBufferWriter};
use zhuye_browser_ipc::{
    BrowserEngineKind, BrowserTabId, HostToSidecar, IPC_PROTOCOL_VERSION, SidecarToHost,
    encode_ipc_message,
};

use super::cef_ipc::{PendingCdpMap, SidecarInner, dispatch_sidecar_msg, read_async_frame};
use crate::HostPlatformSink;
use crate::browser_backend::engine::{BrowserEngine, EngineEvent};
use crate::browser_backend::input::{BrowserInputEvent, to_ipc_payload};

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
        events_tx: mpsc::Sender<EngineEvent>,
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
        #[cfg(target_os = "macos")]
        let mach_rx = super::mach_surface::MachSurfaceRx::start(Arc::clone(&sink));

        let profile = crate::browser_backend::cef_profile_dir();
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
        #[cfg(target_os = "macos")]
        if let Some(rx) = &mach_rx {
            cmd.env("ZHUYE_SURF_SERVICE", rx.service_name())
                .env("ZHUYE_SURF_COOKIE", rx.cookie_hex());
        }
        #[cfg(target_os = "linux")]
        {
            let prev = std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
            let mut paths = vec![cef_runtime_dir.clone()];
            paths.extend(std::env::split_paths(&prev));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("LD_LIBRARY_PATH", joined);
            }
        }
        #[cfg(windows)]
        {
            crate::win_process::apply_windows_no_window_std(&mut cmd);
            let prev = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![cef_runtime_dir.clone()];
            paths.extend(std::env::split_paths(&prev));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动 zhuye-browser-host 失败: {e}"))?;
        #[cfg(target_os = "macos")]
        if let Some(rx) = &mach_rx {
            rx.set_expected_pid(child.id());
        }
        // 异步排空 stderr 防止 64KiB 管道写满导致 Sidecar 阻塞死锁。
        if let Some(stderr) = child.stderr.take() {
            std::thread::Builder::new()
                .name("zhuye-sidecar-stderr".into())
                .spawn(move || {
                    use std::io::{BufRead, BufReader};
                    let reader = BufReader::new(stderr);
                    for line in reader.lines().map_while(Result::ok) {
                        if !line.trim().is_empty() {
                            tracing::debug!(target: "zhuye_browser_host", "{line}");
                        }
                    }
                })
                .ok();
        }

        let kill_and_reap = |child: &mut Child| {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        };

        const MAX_PREAUTH_CONNS: usize = 8;
        const PREAUTH_FRAME_MAX_BYTES: usize = 64 * 1024;
        const PREAUTH_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut pending = tokio::task::JoinSet::new();
        let mut poll_tick = tokio::time::interval(std::time::Duration::from_millis(100));
        poll_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let (mut stream, ready) = loop {
            let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remain.is_zero() {
                pending.abort_all();
                kill_and_reap(&mut child);
                return Err("等待 zhuye-browser-host 认证握手超时".to_string());
            }
            if let Ok(Some(status)) = child.try_wait() {
                pending.abort_all();
                return Err(format!("zhuye-browser-host 握手前提前退出: {status}"));
            }
            tokio::select! {
                _ = poll_tick.tick() => {}
                accepted = listener.accept(), if pending.len() < MAX_PREAUTH_CONNS => {
                    let (mut candidate_stream, _) = match accepted {
                        Ok(conn) => conn,
                        Err(e) => {
                            pending.abort_all();
                            kill_and_reap(&mut child);
                            return Err(format!("接收 Sidecar 连接失败: {e}"));
                        }
                    };
                    let expected = auth_token.clone();
                    pending.spawn(async move {
                        let first = tokio::time::timeout(
                            PREAUTH_READ_TIMEOUT,
                            super::cef_ipc::read_async_frame_bounded(
                                &mut candidate_stream,
                                PREAUTH_FRAME_MAX_BYTES,
                            ),
                        )
                        .await
                        .ok()?
                        .ok()?;
                        let msg = serde_json::from_slice::<SidecarToHost>(&first).ok()?;
                        let token_ok = matches!(
                            &msg,
                            SidecarToHost::Ready { auth_token: Some(tok), .. }
                            if zhuye_browser_ipc::constant_time_eq(
                                tok.as_bytes(),
                                expected.as_bytes(),
                            )
                        );
                        token_ok.then_some((candidate_stream, msg))
                    });
                }
                joined = pending.join_next(), if !pending.is_empty() => {
                    match joined {
                        Some(Ok(Some(ok_pair))) => {
                            pending.abort_all();
                            break ok_pair;
                        }
                        Some(_) => {
                            tracing::warn!("拒绝未携带有效 ZHUYE_SIDECAR_TOKEN 的本地连接尝试");
                        }
                        None => {}
                    }
                }
            }
        };

        let _ = &mut stream;
        match ready {
            SidecarToHost::Ready {
                protocol_version,
                cef_active: true,
                cdp_port,
                cdp_ws_path,
                ..
            } => {
                if protocol_version != IPC_PROTOCOL_VERSION {
                    kill_and_reap(&mut child);
                    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
                    return Err(format!(
                        "Sidecar IPC 协议版本不匹配（宿主 v{IPC_PROTOCOL_VERSION} != Sidecar v{protocol_version}），请升级内置浏览器扩展"
                    ));
                }
                if let Some(cdp) = cdp_port {
                    crate::browser_backend::write_devtools_active_port(
                        &profile,
                        cdp,
                        cdp_ws_path.as_deref(),
                    );
                }
                crate::browser_backend::set_active_profile_dir(Some(profile.clone()));
            }
            SidecarToHost::Ready {
                cef_active: false, ..
            } => {
                kill_and_reap(&mut child);
                return Err("Sidecar 报告 CEF 运行时未激活（未启用 cef-osr 或缺库）".to_string());
            }
            other => {
                kill_and_reap(&mut child);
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
            #[cfg(target_os = "macos")]
            mach_rx,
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
            // 修复原因/依据：写端异常退出时联动取消读端，避免半开连接悬挂。
            write_cancel.cancel();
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
                            let _ = events_tx.try_send(EngineEvent::EngineFault {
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
            // 修复原因/依据：连接断开或读泵退出时主动排空未决 CDP 请求，避免调用方干等 20s 超时。
            let mut pending = pending_clone.lock().await;
            for (_, tx) in pending.drain() {
                let _ = tx.send(Err("zhuye-browser-host 连接已断开".to_string()));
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
        let tid_str = tab_id.as_str();
        let mut comps = Path::new(tid_str).components();
        let safe_tid = !tid_str.is_empty()
            && !tid_str.contains(['/', '\\', '\0'])
            && matches!(comps.next(), Some(std::path::Component::Normal(_)))
            && comps.next().is_none();
        if !safe_tid {
            return Err(format!("非法的浏览器标签页 ID: {tid_str}"));
        }
        let (shm_path, tab_slot) = {
            let mut guard = self.inner.lock().await;
            let path = guard.shm_dir.path().join(format!("{tid_str}.shm"));
            // 先预初始化 SHM 文件确保读端可立即映射（macOS 回落 / 非 macOS 主路径共用）。
            let _writer = ShmTripleBufferWriter::create(&path, DEFAULT_SLOT_CAPACITY)
                .map_err(|e| format!("初始化标签页 SHM 环失败: {e}"))?;
            let reader = ShmTripleBufferReader::open(&path)
                .map_err(|e| format!("打开标签页 SHM 读端失败: {e}"))?;
            guard
                .shm_readers
                .insert(tab_id.clone(), (reader, 0, path.clone()));
            #[cfg(target_os = "macos")]
            let slot = guard.mach_rx.as_ref().map(|rx| rx.alloc_tab_slot(tab_id));
            #[cfg(not(target_os = "macos"))]
            let slot = None;
            (path, slot)
        };
        self.send_msg(&HostToSidecar::CreateTab {
            tab_id: tab_id.clone(),
            initial_url: initial_url.map(str::to_string),
            width: viewport.0,
            height: viewport.1,
            scale_factor,
            shm_path: Some(shm_path.display().to_string()),
            tab_slot,
        })
        .await
    }

    async fn close_tab(&self, tab_id: &BrowserTabId) -> Result<(), String> {
        {
            let mut guard = self.inner.lock().await;
            #[cfg(target_os = "macos")]
            if let Some(rx) = &guard.mach_rx {
                rx.remove_tab(tab_id);
            }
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
        // 修复原因/依据：先保留写泵短暂等待 Shutdown 帧刷出与子进程优雅退出，超时后再取消通道并 SIGKILL。
        let child_opt = { self.inner.lock().await.child.take() };
        if let Some(mut child) = child_opt {
            let mut exited = false;
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                    exited = true;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            if !exited {
                // 修复原因/依据：同步 wait() 可能阻塞 Tokio worker，移入 spawn_blocking 回收子进程。
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = child.kill();
                    let _ = child.wait();
                })
                .await;
            }
        }
        self.cancel.cancel();
        let guard = self.inner.lock().await;
        crate::browser_backend::clear_active_profile_if(&guard.profile_dir);
        let _ = std::fs::remove_file(guard.profile_dir.join("DevToolsActivePort"));
    }
}
