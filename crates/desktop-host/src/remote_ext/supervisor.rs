//! `zhuye-remote-host` Sidecar 进程监督器、TCP 帧双向收发泵、PTY/Shell 事件路由与优雅停机。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::{Mutex as ParkingMutex, RwLock};
use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use zhuye_plugin::{PluginId, PluginManager};
use zhuye_remote_ipc::{
    DownloadAccelSnapshot, HostToRemoteMsg, RemoteConnectStage, RemoteStatus, SidecarRequest,
    SidecarResponse, encode_frame,
};

use super::hosted_pool::HostedSessionPool;
use super::hosted_pty::HostedPtyPool;
use super::supervisor_loop::spawn_and_handshake;
use crate::domain::download_mirrors::{MirrorMode, current_plugin_target_triple};
use crate::services::pty::PtyEvent;
use crate::services::shell::ShellOutputCallback;
use crate::state::MinimalAgent;

pub const REMOTE_PLUGIN_NAME: &str = "remote-connect";
pub const REMOTE_HOST_BIN_ENV: &str = "ZHUYE_REMOTE_HOST_BIN";
const DEV_ALLOW_ENV: &str = "ZHUYE_ALLOW_DEV_REMOTE_SIDECAR";
const RPC_TIMEOUT: Duration = Duration::from_secs(330);

pub type PtyEventCallback = Arc<dyn Fn(PtyEvent) + Send + Sync>;

#[cfg(any(test, feature = "test-support"))]
pub type InProcessSidecarFn =
    fn(
        String,
        String,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>>;

#[cfg(any(test, feature = "test-support"))]
pub(super) static INPROCESS_TEST_SPAWNER: std::sync::OnceLock<InProcessSidecarFn> =
    std::sync::OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
pub fn register_inprocess_test_spawner(f: InProcessSidecarFn) {
    let _ = INPROCESS_TEST_SPAWNER.set(f);
}

type PendingRpcMap = HashMap<u64, oneshot::Sender<Result<SidecarResponse, String>>>;
type ShellCallbackMap = HashMap<String, (Arc<ParkingMutex<u64>>, ShellOutputCallback)>;

pub(super) struct ActiveSidecar {
    pub(super) write_tx: mpsc::Sender<Vec<u8>>,
    pub(super) cancel: CancellationToken,
    pub(super) child: ParkingMutex<Option<Child>>,
    pub(super) hosted_sessions: Arc<HostedSessionPool>,
    pub(super) hosted_pty: Arc<HostedPtyPool>,
    pub(super) pending: Arc<Mutex<PendingRpcMap>>,
    pub(super) sidecar_version: String,
    pub(super) bin_path: Option<PathBuf>,
}

impl Drop for ActiveSidecar {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(mut ch) = self.child.lock().take() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}

/// 挂在每个 [`MinimalAgent`] 内的 `remote-connect` 扩展 Sidecar 监督状态。
pub(crate) struct RemoteSupervisor {
    lifecycle_lock: Mutex<()>,
    active: Mutex<Option<Arc<ActiveSidecar>>>,
    next_req_id: AtomicU64,
    pub(super) status_port: AtomicU16,
    pub(super) remote_status: RwLock<RemoteStatus>,
    tracked_remote_sids: RwLock<HashSet<String>>,
    pub(super) progress_tx: broadcast::Sender<(String, RemoteConnectStage)>,
    pub(super) pty_callbacks: ParkingMutex<HashMap<String, PtyEventCallback>>,
    pub(super) shell_callbacks: ParkingMutex<ShellCallbackMap>,
}

impl Default for RemoteSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteSupervisor {
    pub(crate) fn new() -> Self {
        let (progress_tx, _) = broadcast::channel(256);
        Self {
            lifecycle_lock: Mutex::new(()),
            active: Mutex::new(None),
            next_req_id: AtomicU64::new(1),
            status_port: AtomicU16::new(0),
            remote_status: RwLock::new(RemoteStatus::default()),
            tracked_remote_sids: RwLock::new(HashSet::new()),
            progress_tx,
            pty_callbacks: ParkingMutex::new(HashMap::new()),
            shell_callbacks: ParkingMutex::new(HashMap::new()),
        }
    }

    pub(crate) fn status_port(&self) -> Option<u16> {
        let p = self.status_port.load(Ordering::Acquire);
        (p != 0).then_some(p)
    }

    pub(crate) fn subscribe_progress(&self) -> broadcast::Receiver<(String, RemoteConnectStage)> {
        self.progress_tx.subscribe()
    }

    pub(crate) fn track_sid(&self, sid: &str) {
        self.tracked_remote_sids.write().insert(sid.to_string());
    }

    pub(crate) fn untrack_sid(&self, sid: &str) {
        self.tracked_remote_sids.write().remove(sid);
    }

    pub(crate) fn has_tracked_sid(&self, sid: &str) -> bool {
        self.tracked_remote_sids.read().contains(sid)
    }

    pub(crate) fn register_pty_cb(&self, id: &str, cb: PtyEventCallback) {
        self.pty_callbacks.lock().insert(id.to_string(), cb);
    }

    pub(crate) fn unregister_pty_cb(&self, id: &str) {
        self.pty_callbacks.lock().remove(id);
    }

    pub(crate) fn register_shell_cb(&self, id: &str, cb: ShellOutputCallback) {
        self.shell_callbacks
            .lock()
            .insert(id.to_string(), (Arc::new(ParkingMutex::new(0)), cb));
    }

    pub(crate) fn unregister_shell_cb(&self, id: &str) {
        self.shell_callbacks.lock().remove(id);
    }

    pub(crate) async fn active_info(&self) -> (bool, Option<String>, Option<String>) {
        let g = self.active.lock().await;
        match g.as_ref() {
            Some(a) if !a.cancel.is_cancelled() && !a.write_tx.is_closed() => (
                true,
                Some(a.sidecar_version.clone()),
                a.bin_path.as_ref().map(|p| p.display().to_string()),
            ),
            _ => (false, None, None),
        }
    }

    pub(super) async fn ensure_started(
        &self,
        agent: &MinimalAgent,
    ) -> Result<Arc<ActiveSidecar>, String> {
        if !is_remote_extension_ready(agent) {
            return Err("扩展「Remote Connect」未安装或未启用，请先在扩展中心安装启用".to_string());
        }
        let _guard = self.lifecycle_lock.lock().await;
        {
            let active = self.active.lock().await;
            if let Some(existing) = active.as_ref()
                && !existing.cancel.is_cancelled()
                && !existing.write_tx.is_closed()
            {
                return Ok(existing.clone());
            }
        }
        let handle = spawn_and_handshake(agent, self).await?;
        *self.active.lock().await = Some(handle.clone());
        Ok(handle)
    }

    pub(crate) async fn stop(&self) {
        let _guard = self.lifecycle_lock.lock().await;
        let old = self.active.lock().await.take();
        self.status_port.store(0, Ordering::Release);
        *self.remote_status.write() = RemoteStatus::disconnected("扩展已停用或停止");
        if let Some(sidecar) = old {
            if let Ok(bytes) = encode_frame(&HostToRemoteMsg::Shutdown) {
                let _ = sidecar.write_tx.try_send(bytes);
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
            sidecar.cancel.cancel();
            sidecar.hosted_sessions.shutdown_all().await;
            sidecar.hosted_pty.shutdown_all();
            if let Some(mut ch) = sidecar.child.lock().take() {
                let _ = ch.kill();
                let _ = ch.wait();
            }
        }
    }

    pub(crate) async fn push_config_if_running(&self, agent: &MinimalAgent) {
        let active_opt = self.active.lock().await.clone();
        if let Some(sidecar) = active_opt
            && !sidecar.cancel.is_cancelled()
            && let Ok(bytes) = encode_frame(&HostToRemoteMsg::UpdateConfig {
                config: agent.remote_config(),
                download_accel: snapshot_download_accel(),
            })
        {
            let _ = sidecar.write_tx.try_send(bytes);
        }
    }

    pub(crate) async fn call(
        &self,
        agent: &MinimalAgent,
        req: SidecarRequest,
    ) -> Result<SidecarResponse, String> {
        let sidecar = self.ensure_started(agent).await?;
        call_on_active(&self.next_req_id, &sidecar, req).await
    }

    pub(crate) async fn try_call_if_running(
        &self,
        req: SidecarRequest,
    ) -> Option<Result<SidecarResponse, String>> {
        let sidecar = {
            let g = self.active.lock().await;
            g.as_ref()
                .filter(|a| !a.cancel.is_cancelled() && !a.write_tx.is_closed())
                .cloned()
        }?;
        Some(call_on_active(&self.next_req_id, &sidecar, req).await)
    }
}

async fn call_on_active(
    next_id: &AtomicU64,
    sidecar: &Arc<ActiveSidecar>,
    req: SidecarRequest,
) -> Result<SidecarResponse, String> {
    let req_id = next_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    sidecar.pending.lock().await.insert(req_id, tx);
    let bytes = match encode_frame(&HostToRemoteMsg::Request { req_id, req }) {
        Ok(b) => b,
        Err(e) => {
            sidecar.pending.lock().await.remove(&req_id);
            return Err(e);
        }
    };
    if sidecar.write_tx.try_send(bytes).is_err() {
        sidecar.pending.lock().await.remove(&req_id);
        return Err("写入 remote-host Sidecar IPC 通道已满或已关闭".to_string());
    }
    tokio::time::timeout(RPC_TIMEOUT, rx)
        .await
        .map_err(|_| "remote-host Sidecar RPC 响应超时".to_string())?
        .map_err(|_| "remote-host Sidecar 连接已断开".to_string())?
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// 读取已安装插件表，返回 `(install_path, version)`（若已安装 `remote-connect`）。
pub fn installed_remote_plugin_entry() -> Option<(PathBuf, String)> {
    let root = zhuye_plugin::default_plugins_root()?;
    let mgr = PluginManager::load(root).ok()?;
    mgr.list_installed().into_iter().find_map(|(id, entry)| {
        (id.name() == REMOTE_PLUGIN_NAME).then_some((entry.install_path, entry.version))
    })
}

/// 检查 `remote-connect` 插件是否已在 config.toml `enabled_plugins` 启用且未被 `disabled_plugins` 禁用。
pub fn is_remote_extension_enabled(agent: &MinimalAgent) -> bool {
    let matches_remote = |raw: &str| {
        PluginId::parse_user_input(raw)
            .map(|id| id.name() == REMOTE_PLUGIN_NAME)
            .unwrap_or_else(|_| raw.split('@').next().unwrap_or(raw).trim() == REMOTE_PLUGIN_NAME)
    };
    let cfg = agent.inner.cfg.read();
    cfg.plugins
        .enabled_plugins
        .iter()
        .any(|r| matches_remote(r))
        && !cfg
            .plugins
            .disabled_plugins
            .iter()
            .any(|r| matches_remote(r))
}

/// 解析 `zhuye-remote-host` 二进制路径（`ZHUYE_REMOTE_HOST_BIN` -> 已安装插件目录 -> `ZHUYE_ALLOW_DEV_REMOTE_SIDECAR=1`）。
pub fn resolve_sidecar_bin() -> Option<PathBuf> {
    resolve_sidecar_bin_inner(true)
}

/// 隔离单测优先使用编译期最新内存 Sidecar，避免被并发测试写盘的假插件脚本误导。
pub(super) fn resolve_sidecar_bin_for_agent(agent: &MinimalAgent) -> Option<PathBuf> {
    let allow_global_plugin =
        !(agent.inner.host_workspace.is_isolated() && has_inprocess_fallback());
    resolve_sidecar_bin_inner(allow_global_plugin)
}

fn resolve_sidecar_bin_inner(allow_global_plugin: bool) -> Option<PathBuf> {
    if let Some(env_bin) = std::env::var_os(REMOTE_HOST_BIN_ENV).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env_bin);
        if p.is_file() {
            return Some(p);
        }
    }
    let bin = exe_name("zhuye-remote-host");
    if allow_global_plugin && let Some((install_path, _)) = installed_remote_plugin_entry() {
        let mut cands = Vec::new();
        if let Some(triple) = current_plugin_target_triple() {
            cands.push(install_path.join("bin").join(triple).join(&bin));
        }
        cands.push(install_path.join("bin").join(&bin));
        cands.push(install_path.join(&bin));
        if let Some(found) = cands.into_iter().find(|p| p.is_file()) {
            return Some(found);
        }
    }
    if std::env::var_os(DEV_ALLOW_ENV).is_some_and(|v| v == "1")
        && let Ok(cur) = std::env::current_exe()
    {
        for dir in [cur.parent(), cur.parent().and_then(|p| p.parent())]
            .into_iter()
            .flatten()
        {
            let cand = dir.join(&bin);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// 扩展是否已安装且在配置中启用（可激活 Sidecar）。
pub fn is_remote_extension_ready(agent: &MinimalAgent) -> bool {
    if !is_remote_extension_enabled(agent) {
        return false;
    }
    if installed_remote_plugin_entry().is_some() {
        return resolve_sidecar_bin().is_some() || has_inprocess_fallback();
    }
    std::env::var_os(REMOTE_HOST_BIN_ENV).is_some_and(|v| !v.is_empty()) || has_inprocess_fallback()
}

fn has_inprocess_fallback() -> bool {
    #[cfg(test)]
    {
        true
    }
    #[cfg(all(not(test), feature = "test-support"))]
    {
        INPROCESS_TEST_SPAWNER.get().is_some()
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        false
    }
}

pub fn snapshot_download_accel() -> DownloadAccelSnapshot {
    let opts = crate::services::download::global_accel_options();
    let mode = match opts.mode {
        MirrorMode::AutoFailover => "gh_proxy",
        MirrorMode::DirectFirst => "github_direct",
        MirrorMode::CustomOnly => "custom",
    };
    DownloadAccelSnapshot {
        mode: mode.to_string(),
        custom_mirror: opts.custom_mirror,
    }
}
