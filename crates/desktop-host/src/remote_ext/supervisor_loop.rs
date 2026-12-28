//! `remote-connect` Sidecar 进程拉起、TCP 握手、读写循环与推送事件分发。

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use parking_lot::Mutex as ParkingMutex;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;
use zhuye_remote_ipc::{
    HostToRemoteMsg, PtyEventDto, REMOTE_IPC_PROTOCOL_VERSION, RemoteStatus, RemoteToHostMsg,
    SidecarPushEvent, read_frame,
};

use super::hosted_pool::HostedSessionPool;
use super::hosted_pty::HostedPtyPool;
use super::reverse_rpc::handle_reverse_request;
#[cfg(any(test, feature = "test-support"))]
use super::supervisor::INPROCESS_TEST_SPAWNER;
use super::supervisor::{
    ActiveSidecar, RemoteSupervisor, resolve_sidecar_bin_for_agent, snapshot_download_accel,
};
use crate::domain::codec::base64_decode;
use crate::domain::submodule_cli::upstream_submodule_version;
use crate::services::pty::PtyEvent;
use crate::services::shell::ShellOutputChunk;
use crate::state::MinimalAgent;

#[cfg(test)]
fn inprocess_fallback_client(
    addr: String,
    token: String,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> {
    Box::pin(async move { zhuye_remote_host::ipc_client::run_sidecar_client(&addr, &token).await })
}

fn current_zhuye_home_str(agent: &MinimalAgent) -> Option<String> {
    if agent.inner.host_workspace.is_isolated()
        && let Some(p) = agent.inner.host_workspace.remote_config_file()
        && let Some(dir) = p.parent()
    {
        return Some(dir.display().to_string());
    }
    std::env::var("ZHUYE_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

pub(super) async fn spawn_and_handshake(
    agent: &MinimalAgent,
    sup: &RemoteSupervisor,
) -> Result<Arc<ActiveSidecar>, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("绑定 remote-host IPC 监听失败: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = uuid::Uuid::new_v4().to_string();
    let addr = format!("127.0.0.1:{port}");

    let bin_opt: Option<PathBuf> = resolve_sidecar_bin_for_agent(agent);
    let child = if let Some(ref bin_path) = bin_opt {
        let mut cmd = Command::new(bin_path);
        cmd.arg("--connect")
            .arg(&addr)
            .env("ZHUYE_SIDECAR_TOKEN", &token)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        crate::win_process::apply_windows_no_window_std(&mut cmd);
        let c = cmd
            .spawn()
            .map_err(|e| format!("启动 {} 失败: {e}", bin_path.display()))?;
        Some(c)
    } else {
        #[cfg(test)]
        {
            let spawner = INPROCESS_TEST_SPAWNER
                .get()
                .copied()
                .unwrap_or(inprocess_fallback_client);
            let a_c = addr.clone();
            let t_c = token.clone();
            agent.spawn_task(async move {
                if let Err(e) = spawner(a_c, t_c).await {
                    tracing::debug!(target: "zhuye_remote", "in-process sidecar exited: {e}");
                }
            });
            None
        }
        #[cfg(all(not(test), feature = "test-support"))]
        {
            let Some(&spawner) = INPROCESS_TEST_SPAWNER.get() else {
                return Err(
                    "未找到 zhuye-remote-host 可执行文件，请先在扩展中心下载或重装扩展".to_string(),
                );
            };
            let a_c = addr.clone();
            let t_c = token.clone();
            agent.spawn_task(async move {
                if let Err(e) = spawner(a_c, t_c).await {
                    tracing::debug!(target: "zhuye_remote", "in-process sidecar exited: {e}");
                }
            });
            None
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            return Err(
                "未找到 zhuye-remote-host 可执行文件，请先在扩展中心下载安装「Remote Connect」"
                    .to_string(),
            );
        }
    };

    // 修复原因/依据：握手或版本校验失败路径统一经 RAII 守卫 kill+wait 回收 Sidecar，防止残留孤儿进程。
    struct ChildReapGuard(Option<std::process::Child>);
    impl Drop for ChildReapGuard {
        fn drop(&mut self) {
            if let Some(mut ch) = self.0.take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
    }
    let mut child_guard = ChildReapGuard(child);

    let stream = accept_authenticated_client(&listener, &mut child_guard.0, &token).await?;
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();

    zhuye_remote_ipc::write_frame(
        &mut writer,
        &HostToRemoteMsg::Hello {
            token,
            protocol_version: REMOTE_IPC_PROTOCOL_VERSION,
            submodule_version: upstream_submodule_version().to_string(),
            zhuye_home: current_zhuye_home_str(agent),
            is_isolated: agent.inner.host_workspace.is_isolated(),
            config: agent.remote_config(),
            download_accel: snapshot_download_accel(),
        },
    )
    .await?;

    let ready: RemoteToHostMsg =
        tokio::time::timeout(Duration::from_secs(10), read_frame(&mut reader))
            .await
            .map_err(|_| "等待 remote-host Ready 响应超时".to_string())??;
    let (sidecar_version, status_port) = match ready {
        RemoteToHostMsg::Ready {
            protocol_version,
            sidecar_version,
            status_port,
        } => {
            if protocol_version != REMOTE_IPC_PROTOCOL_VERSION {
                return Err(format!("remote-host 协议版本不兼容: {protocol_version}"));
            }
            (sidecar_version, status_port)
        }
        _ => return Err("remote-host 首帧应为 Ready".to_string()),
    };

    sup.status_port
        .store(status_port.unwrap_or(0), Ordering::Release);
    *sup.remote_status.write() = RemoteStatus {
        state: "connected".to_string(),
        message: status_port.map(|p| format!("P2P/状态服务已监听 :{p}")),
        endpoint: status_port.map(|p| format!("0.0.0.0:{p}")),
        since_ms: Some(chrono::Utc::now().timestamp_millis()),
    };

    const SIDECAR_WRITE_CAP: usize = 1024;
    const MAX_CONCURRENT_REVERSE_REQS: usize = 64;
    let (write_tx, mut write_rx) = mpsc::channel::<Vec<u8>>(SIDECAR_WRITE_CAP);
    let cancel = CancellationToken::new();
    let active = Arc::new(ActiveSidecar {
        write_tx: write_tx.clone(),
        cancel: cancel.clone(),
        child: ParkingMutex::new(child_guard.0.take()),
        hosted_sessions: Arc::new(HostedSessionPool::new()),
        hosted_pty: Arc::new(HostedPtyPool::new()),
        pending: Arc::new(Mutex::new(HashMap::new())),
        sidecar_version,
        bin_path: bin_opt,
    });

    let cancel_w = cancel.clone();
    agent.spawn_task(async move {
        loop {
            tokio::select! {
                _ = cancel_w.cancelled() => break,
                maybe_bytes = write_rx.recv() => match maybe_bytes {
                    Some(bytes) => {
                        if writer.write_all(&bytes).await.is_err() || writer.flush().await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
        }
        cancel_w.cancel();
    });

    let agent_r = agent.clone();
    let active_r = active.clone();
    let rev_sem = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_REVERSE_REQS));
    agent.spawn_task(async move {
        loop {
            let msg: RemoteToHostMsg = tokio::select! {
                _ = active_r.cancel.cancelled() => break,
                res = read_frame(&mut reader) => match res {
                    Ok(m) => m,
                    Err(_) => break,
                }
            };
            match msg {
                RemoteToHostMsg::ClientAuth { .. } | RemoteToHostMsg::Ready { .. } => {}
                RemoteToHostMsg::Response { req_id, result } => {
                    if let Some(tx) = active_r.pending.lock().await.remove(&req_id) {
                        let _ = tx.send(result);
                    }
                }
                RemoteToHostMsg::ReverseRequest { rev_id, req } => {
                    let Ok(permit) = rev_sem.clone().try_acquire_owned() else {
                        if let Ok(bytes) =
                            zhuye_remote_ipc::encode_frame(&HostToRemoteMsg::ReverseResponse {
                                rev_id,
                                result: Err("宿主忙：并发反向请求已达上限".to_string()),
                            })
                        {
                            let _ = write_tx.try_send(bytes);
                        }
                        continue;
                    };
                    let a_c = agent_r.clone();
                    let s_c = active_r.clone();
                    let tx_c = write_tx.clone();
                    let cancel_req = active_r.cancel.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        // 修复原因/依据：反向 RPC 必须设超时，防止单次慢请求永久占用 rev_sem 并发许可导致 Sidecar 饥饿。
                        let result = tokio::select! {
                            _ = cancel_req.cancelled() => return,
                            res = tokio::time::timeout(
                                Duration::from_secs(30),
                                handle_reverse_request(
                                    &a_c,
                                    &s_c.hosted_sessions,
                                    &s_c.hosted_pty,
                                    &tx_c,
                                    req,
                                ),
                            ) => match res {
                                Ok(r) => r,
                                Err(_) => Err("宿主反向请求超时（30s）".to_string()),
                            },
                        };
                        let encoded =
                            zhuye_remote_ipc::encode_frame(&HostToRemoteMsg::ReverseResponse {
                                rev_id,
                                result,
                            })
                            .or_else(|err| {
                                zhuye_remote_ipc::encode_frame(&HostToRemoteMsg::ReverseResponse {
                                    rev_id,
                                    result: Err(format!("宿主反向响应编码失败: {err}")),
                                })
                            });
                        if let Ok(bytes) = encoded {
                            // 修复原因/依据：高流量 PTY 输出可能占满 write_tx，ReverseResponse 改用可取消等待投递避免静默丢失。
                            tokio::select! {
                                _ = cancel_req.cancelled() => {}
                                res = tx_c.send(bytes) => {
                                    if res.is_err() {
                                        tracing::warn!(
                                            rev_id,
                                            "remote-host IPC 写队列已关闭，丢弃反向响应"
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
                RemoteToHostMsg::Push { event } => {
                    dispatch_sidecar_push(&agent_r, event);
                }
            }
        }
        active_r.cancel.cancel();
        // 修复原因/依据：Sidecar 意外断开时主动回收所有托管会话与本地 PTY，防止孤儿进程和悬挂线程泄漏。
        active_r.hosted_sessions.shutdown_all().await;
        active_r.hosted_pty.shutdown_all();
        let sup_ref = &agent_r.inner.remote_manager;
        sup_ref.status_port.store(0, Ordering::Release);
        *sup_ref.remote_status.write() = RemoteStatus::disconnected("Sidecar 连接已关闭");
        let drained_shells: Vec<_> = sup_ref.shell_callbacks.lock().drain().collect();
        for (id, (seq_lock, cb)) in drained_shells {
            let mut seq = seq_lock.lock();
            *seq = seq.saturating_add(1);
            cb(ShellOutputChunk {
                session_id: id,
                stream: "exit".into(),
                data: "disconnected".into(),
                seq: *seq,
            });
        }
        let drained_ptys: Vec<_> = sup_ref.pty_callbacks.lock().drain().collect();
        for (id, cb) in drained_ptys {
            cb(PtyEvent::Exit { id });
        }
        let mut pending = active_r.pending.lock().await;
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err("remote-host Sidecar 进程意外退出".to_string()));
        }
    });

    Ok(active)
}

fn dispatch_sidecar_push(agent: &MinimalAgent, event: SidecarPushEvent) {
    let sup = &agent.inner.remote_manager;
    match event {
        SidecarPushEvent::ConnectProgress { op_id, stage } => {
            let _ = sup.progress_tx.send((op_id, stage));
        }
        SidecarPushEvent::ScopedRemoteEvent { sid, event } => {
            let is_fg = agent.foreground_remote_session().as_deref() == Some(sid.as_str());
            agent
                .sessions()
                .emit_scoped_remote_event(&sid, is_fg, *event);
        }
        SidecarPushEvent::PtyEvent(dto) => match dto {
            PtyEventDto::Output { id, data_b64 } => {
                if let Some(cb) = sup.pty_callbacks.lock().get(&id).cloned()
                    && let Some(data) = base64_decode(&data_b64)
                {
                    cb(PtyEvent::Output { id, data });
                }
            }
            PtyEventDto::Exit { id, .. } => {
                if let Some(cb) = sup.pty_callbacks.lock().remove(&id) {
                    cb(PtyEvent::Exit { id });
                }
            }
        },
        SidecarPushEvent::StatusServerStateChanged { port } => {
            sup.status_port.store(port.unwrap_or(0), Ordering::Release);
            *sup.remote_status.write() = match port {
                Some(p) => RemoteStatus {
                    state: "connected".into(),
                    message: Some(format!("P2P/状态服务已监听 :{p}")),
                    endpoint: Some(format!("0.0.0.0:{p}")),
                    since_ms: Some(chrono::Utc::now().timestamp_millis()),
                },
                None => RemoteStatus::disconnected("P2P/状态服务已停止"),
            };
        }
        SidecarPushEvent::SshShellOutput { id, stream, data } => {
            if let Some((seq_lock, cb)) = sup.shell_callbacks.lock().get(&id).cloned() {
                let mut seq = seq_lock.lock();
                *seq = seq.saturating_add(1);
                cb(ShellOutputChunk {
                    session_id: id,
                    stream,
                    data,
                    seq: *seq,
                });
            }
        }
        SidecarPushEvent::SshShellExited { id, data } => {
            if let Some((seq_lock, cb)) = sup.shell_callbacks.lock().remove(&id) {
                let mut seq = seq_lock.lock();
                *seq = seq.saturating_add(1);
                cb(ShellOutputChunk {
                    session_id: id,
                    stream: "exit".into(),
                    data,
                    seq: *seq,
                });
            }
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a);
    let db = Sha256::digest(b);
    let mut diff = 0u8;
    for (&x, &y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn accept_authenticated_client(
    listener: &TcpListener,
    child: &mut Option<std::process::Child>,
    expected_token: &str,
) -> Result<tokio::net::TcpStream, String> {
    const MAX_PENDING_AUTH: usize = 16;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut auth_tasks: tokio::task::JoinSet<Option<tokio::net::TcpStream>> =
        tokio::task::JoinSet::new();
    let expected = Arc::new(expected_token.to_string());
    loop {
        if let Some(c) = child.as_mut()
            && let Ok(Some(st)) = c.try_wait()
        {
            return Err(format!(
                "zhuye-remote-host Sidecar 在建立握手前已提前退出（{st}）"
            ));
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Err("等待 zhuye-remote-host Sidecar 握手连接超时".to_string());
        }
        let step = (now + Duration::from_millis(50)).min(deadline);
        // 修复原因/依据：并发鉴权已接受的回环连接，防止恶意占位连接串行阻塞真实 Sidecar 握手超时。
        tokio::select! {
            res = auth_tasks.join_next(), if !auth_tasks.is_empty() => {
                if let Some(Ok(Some(stream))) = res {
                    auth_tasks.abort_all();
                    return Ok(stream);
                }
            }
            accepted = tokio::time::timeout_at(step, listener.accept()) => match accepted {
                Ok(Ok((stream, _))) => {
                    if auth_tasks.len() >= MAX_PENDING_AUTH {
                        tracing::warn!(target: "zhuye_remote", "待鉴权回环 IPC 连接过多，丢弃新连接");
                        continue;
                    }
                    let exp = Arc::clone(&expected);
                    auth_tasks.spawn(async move {
                        let (mut reader, writer) = stream.into_split();
                        let auth_res = tokio::time::timeout(
                            Duration::from_secs(2),
                            read_frame::<_, RemoteToHostMsg>(&mut reader),
                        )
                        .await;
                        let ok = matches!(
                            auth_res,
                            Ok(Ok(RemoteToHostMsg::ClientAuth { ref token }))
                                if constant_time_eq(token.as_bytes(), exp.as_bytes())
                        );
                        if ok {
                            reader.reunite(writer).ok()
                        } else {
                            tracing::warn!(target: "zhuye_remote", "拒绝未通过令牌鉴权的回环 IPC 连接");
                            None
                        }
                    });
                }
                Ok(Err(e)) => return Err(format!("接收 remote-host 连接失败: {e}")),
                Err(_) => continue,
            }
        }
    }
}
