//! `BrowserActuator` —— 多标签页生命周期、Session Lease、`USER_TAKEOVER` / `USER_STOP` 仲裁、
//! 受控下载追踪与状态广播中枢。

pub(super) mod actuator_diag;
pub(super) mod actuator_events;
pub(super) mod actuator_tabs;

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::{BrowserTabId, DownloadItem, TabLifecycleState};

use super::cdp_diagnostics::{ConsoleEntry, NetworkEntry, RouteRule, SubframeTarget, now_epoch_ms};
use super::engine::{BrowserEngine, EngineEvent};
use super::external_engine::ExternalCdpEngine;
use crate::HostPlatformSink;
use crate::domain::browser::BrowserWorkbenchSnapshot;
use crate::domain::browser::lease::{ActuatorAbortReason, TabLease};
use crate::domain::browser::policy::{BrowserPolicyConfig, controlled_download_dir};
use crate::domain::browser::runtime_manifest::{
    discover_cef_runtime_dir, discover_sidecar_executable,
};
use crate::domain::browser::snapshot::AxSnapshot;
use crate::domain::browser::tab::{DEFAULT_VIEWPORT, TabRecord, resolve_tab_for_session};

pub(super) const MAX_LOG_ENTRIES: usize = 200;

/// 单个受控标签页的宿主运行时上下文。
pub(super) struct TabRuntime {
    pub(super) record: TabRecord,
    pub(super) lease: TabLease,
    pub(super) last_snapshot: Option<AxSnapshot>,
    pub(super) console_logs: VecDeque<String>,
    pub(super) network_errors: VecDeque<String>,
    pub(super) console_entries: VecDeque<ConsoleEntry>,
    pub(super) network_entries: VecDeque<NetworkEntry>,
    pub(super) inflight_requests: HashSet<String>,
    pub(super) last_network_activity_ms: u64,
    pub(super) subframes: Vec<SubframeTarget>,
    pub(super) route_rules: Vec<RouteRule>,
    pub(super) action_cancel: CancellationToken,
}

impl TabRuntime {
    pub(super) fn new(record: TabRecord) -> Self {
        Self {
            record,
            lease: TabLease::Idle,
            last_snapshot: None,
            console_logs: VecDeque::with_capacity(MAX_LOG_ENTRIES),
            network_errors: VecDeque::with_capacity(MAX_LOG_ENTRIES),
            console_entries: VecDeque::with_capacity(MAX_LOG_ENTRIES),
            network_entries: VecDeque::with_capacity(MAX_LOG_ENTRIES),
            inflight_requests: HashSet::new(),
            last_network_activity_ms: now_epoch_ms(),
            subframes: Vec::new(),
            route_rules: Vec::new(),
            action_cancel: CancellationToken::new(),
        }
    }
}

pub(super) struct ActuatorInner {
    pub(super) engine: Option<Arc<dyn BrowserEngine>>,
    pub(super) tabs: HashMap<BrowserTabId, TabRuntime>,
    pub(super) tab_order: Vec<BrowserTabId>,
    pub(super) active_tab: Option<BrowserTabId>,
    pub(super) next_tab_seq: u64,
    pub(super) downloads: Vec<DownloadItem>,
    pub(super) policy: BrowserPolicyConfig,
    pub(super) preferred_engine: Option<zhuye_browser_ipc::BrowserEngineKind>,
    pub(super) pw_install_busy: bool,
    pub(super) pw_install_message: Option<String>,
    pub(super) pw_install_error: bool,
    pub(super) ime_bounds: Option<(BrowserTabId, [f32; 4])>,
    pub(super) last_fault_message: Option<String>,
    pub(super) events_task_cancel: Option<CancellationToken>,
}

impl Default for ActuatorInner {
    fn default() -> Self {
        Self {
            engine: None,
            tabs: HashMap::new(),
            tab_order: Vec::new(),
            active_tab: None,
            next_tab_seq: 1,
            downloads: Vec::new(),
            policy: BrowserPolicyConfig::default(),
            preferred_engine: None,
            pw_install_busy: false,
            pw_install_message: None,
            pw_install_error: false,
            ime_bounds: None,
            last_fault_message: None,
            events_task_cancel: None,
        }
    }
}

/// 全局受控浏览器仲裁与执行器（存放于 [`crate::state::MinimalAgentInner`]）。
#[derive(Clone, Default)]
pub struct BrowserActuator {
    pub(super) inner: Arc<Mutex<ActuatorInner>>,
    /// 串行化冷启动引擎探测与子进程拉起，防止并发 `browser_*` 调用重复启动多个 Chromium/CEF。
    launch_lock: Arc<Mutex<()>>,
}

impl BrowserActuator {
    /// 构造空闲浏览器仲裁器。
    pub fn new() -> Self {
        Self::default()
    }

    /// 同步安全策略（从最新 `[sandbox]` 网络配置刷新）。
    pub async fn sync_policy(&self, cfg: &zhuye_config::ZhuyeConfig) {
        let mut guard = self.inner.lock().await;
        guard.policy.allowlist = cfg.sandbox.network_allowlist.clone();
        guard.policy.strict_allowlist = cfg.sandbox.strict_network;
    }

    /// 获取当前安全策略快照。
    pub async fn policy(&self) -> BrowserPolicyConfig {
        self.inner.lock().await.policy.clone()
    }

    /// 确保浏览器引擎与至少一个可用标签页就绪；优先选择 CEF Sidecar（若可用），否则回退本机 Chrome。
    pub async fn ensure_ready(
        &self,
        agent: &crate::state::MinimalAgent,
        initial_url: Option<&str>,
    ) -> Result<(Arc<dyn BrowserEngine>, BrowserTabId), String> {
        let sink = agent
            .platform_sink()
            .ok_or_else(|| "应用句柄未就绪，无法启动浏览器面板".to_string())?;

        // 快速路径：已有激活引擎与标签页时免去启动锁争用。
        {
            let guard = self.inner.lock().await;
            if let Some(engine) = guard.engine.clone()
                && let Some(tab_id) = guard
                    .active_tab
                    .clone()
                    .or_else(|| guard.tab_order.first().cloned())
            {
                return Ok((engine, tab_id));
            }
        }

        let _launch_guard = self.launch_lock.lock().await;
        // 二次检查（可能已在等待 launch_lock 期间由另一并发请求完成启动）。
        {
            let guard = self.inner.lock().await;
            if let Some(engine) = guard.engine.clone()
                && let Some(tab_id) = guard
                    .active_tab
                    .clone()
                    .or_else(|| guard.tab_order.first().cloned())
            {
                return Ok((engine, tab_id));
            }
        }

        // 启动引擎（不持锁跨 await）。
        let (events_tx, events_rx) = mpsc::channel::<EngineEvent>(1024);
        let engine = self
            .launch_preferred_engine(sink.clone(), events_tx)
            .await?;
        let dl_dir = controlled_download_dir(
            Some(&agent.workspace()),
            &zhuye_config::paths::data_path_or_relative(&[]),
            agent.bound_session_id().map(|s| s.to_string()).as_deref(),
        );
        if let Err(error) = std::fs::create_dir_all(&dl_dir) {
            tracing::warn!(dir = %dl_dir.display(), %error, "创建浏览器下载目录失败");
        }
        if let Err(error) = engine.set_download_dir(&dl_dir).await {
            tracing::warn!(dir = %dl_dir.display(), %error, "同步浏览器下载目录失败");
        }

        let ev_cancel = CancellationToken::new();
        self.spawn_event_loop(events_rx, sink.clone(), ev_cancel.clone());

        let tab_id = {
            let mut guard = self.inner.lock().await;
            guard.engine = Some(engine.clone());
            guard.events_task_cancel = Some(ev_cancel.clone());
            let seq = guard.next_tab_seq;
            guard.next_tab_seq += 1;
            BrowserTabId::new(format!("tab-{seq}"))
        };

        let target_url = initial_url.unwrap_or("about:blank");
        if let Err(err) = engine
            .create_tab(&tab_id, Some(target_url), DEFAULT_VIEWPORT, 1.0)
            .await
        {
            // 修复原因/依据：首次创建标签页失败时必须回滚已登记的引擎与事件任务，避免留下无标签僵死态。
            ev_cancel.cancel();
            engine.shutdown().await;
            let mut guard = self.inner.lock().await;
            guard.engine = None;
            guard.events_task_cancel = None;
            return Err(err);
        }

        let snap = {
            let mut guard = self.inner.lock().await;
            let rec = TabRecord::new(
                tab_id.clone(),
                agent.bound_session_id().map(|s| s.to_string()),
                target_url.to_string(),
                DEFAULT_VIEWPORT,
                engine.kind(),
            );
            guard.tabs.insert(tab_id.clone(), TabRuntime::new(rec));
            guard.tab_order.push(tab_id.clone());
            guard.active_tab = Some(tab_id.clone());
            guard.last_fault_message = None;
            Self::build_snapshot_locked(&guard)
        };
        sink.emit_browser_state(snap);
        Ok((engine, tab_id))
    }

    async fn launch_preferred_engine(
        &self,
        sink: Arc<dyn HostPlatformSink>,
        events_tx: mpsc::Sender<EngineEvent>,
    ) -> Result<Arc<dyn BrowserEngine>, String> {
        let force_external = {
            let guard = self.inner.lock().await;
            guard.preferred_engine == Some(zhuye_browser_ipc::BrowserEngineKind::ExternalCdp)
        };
        let exe = std::env::current_exe().ok();
        if !force_external
            && let (Some(cef_dir), Some(sidecar)) = (
                discover_cef_runtime_dir(exe.as_deref()),
                discover_sidecar_executable(exe.as_deref()),
            )
        {
            match super::cef_engine::CefSidecarEngine::connect(
                sidecar,
                cef_dir,
                sink.clone(),
                events_tx.clone(),
            )
            .await
            {
                Ok(cef) => return Ok(Arc::new(cef)),
                Err(err) => {
                    tracing::warn!(target: "zhuye_browser", %err, "CEF Sidecar 启动失败，自动回落本机 Chrome CDP");
                }
            }
        }
        let external = ExternalCdpEngine::connect_or_launch(sink, events_tx).await?;
        Ok(Arc::new(external))
    }

    /// 返回最新完整工作台快照（无副作用，不自动启动）。
    pub async fn snapshot(&self) -> BrowserWorkbenchSnapshot {
        let guard = self.inner.lock().await;
        Self::build_snapshot_locked(&guard)
    }

    /// 解析某个会话应该操作的标签页（若未传 `tab_id` 则按会话归属或当前激活页回落）。
    pub async fn resolve_target_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        requested_tab_id: Option<&str>,
        session_id: Option<&str>,
        auto_launch: bool,
    ) -> Result<(Arc<dyn BrowserEngine>, BrowserTabId), String> {
        {
            let guard = self.inner.lock().await;
            if let Some(engine) = guard.engine.clone() {
                let records: HashMap<BrowserTabId, TabRecord> = guard
                    .tabs
                    .iter()
                    .map(|(k, v)| (k.clone(), v.record.clone()))
                    .collect();
                if let Some(found) = resolve_tab_for_session(
                    &records,
                    &guard.tab_order,
                    guard.active_tab.as_ref(),
                    requested_tab_id,
                    session_id,
                ) {
                    return Ok((engine, found));
                }
                if requested_tab_id.is_some() {
                    return Err(format!(
                        "指定标签页不存在: {}",
                        requested_tab_id.unwrap_or("")
                    ));
                }
            }
        }
        if !auto_launch {
            return Err("浏览器未启动".to_string());
        }
        self.ensure_ready(agent, None).await
    }

    /// 在租约与取消保护下执行一次 Agent 浏览器操作。
    pub async fn run_agent_op<T, F, Fut>(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
        session_id: &str,
        action_label: impl Into<String>,
        cursor_norm: Option<(f64, f64)>,
        f: F,
    ) -> Result<T, String>
    where
        F: FnOnce(Arc<dyn BrowserEngine>) -> Fut,
        Fut: Future<Output = Result<T, String>>,
    {
        let label = action_label.into();
        let (engine, action_cancel, was_parked, snap_begin) = {
            let mut guard = self.inner.lock().await;
            let engine = guard
                .engine
                .clone()
                .ok_or_else(|| "浏览器引擎尚未就绪".to_string())?;
            let rt = guard
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| format!("标签页不存在: {tab_id}"))?;
            rt.lease
                .acquire_agent(session_id, &label, cursor_norm, now_ms())
                .map_err(|r| r.to_string())?;
            let was_parked = rt.record.lifecycle == TabLifecycleState::Parked;
            let cancel = rt.action_cancel.clone();
            let snap = Self::build_snapshot_locked(&guard);
            (engine, cancel, was_parked, snap)
        };
        self.broadcast_snapshot(agent, snap_begin);

        struct AgentOpLeaseGuard {
            inner: Arc<Mutex<ActuatorInner>>,
            engine: Arc<dyn BrowserEngine>,
            tab_id: BrowserTabId,
            session_id: String,
            was_parked: bool,
            armed: bool,
        }
        impl Drop for AgentOpLeaseGuard {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                // 修复原因/依据：Future 被外层超时/select 取消丢弃时仍需释放标签页租约，避免会话死锁占用。
                let inner = Arc::clone(&self.inner);
                let engine = Arc::clone(&self.engine);
                let tab_id = self.tab_id.clone();
                let session_id = std::mem::take(&mut self.session_id);
                let was_parked = self.was_parked;
                if let Ok(mut guard) = inner.try_lock() {
                    let mut parked_now = false;
                    if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                        rt.lease.release_agent(&session_id);
                        parked_now = rt.record.lifecycle == TabLifecycleState::Parked;
                    }
                    drop(guard);
                    if was_parked
                        && parked_now
                        && let Ok(handle) = tokio::runtime::Handle::try_current()
                    {
                        handle.spawn(async move {
                            let _ = engine.set_tab_visible(&tab_id, false).await;
                        });
                    }
                } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        let parked_now = {
                            let mut guard = inner.lock().await;
                            let mut p = false;
                            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                                rt.lease.release_agent(&session_id);
                                p = rt.record.lifecycle == TabLifecycleState::Parked;
                            }
                            p
                        };
                        if was_parked && parked_now {
                            let _ = engine.set_tab_visible(&tab_id, false).await;
                        }
                    });
                }
            }
        }
        let mut lease_guard = AgentOpLeaseGuard {
            inner: Arc::clone(&self.inner),
            engine: engine.clone(),
            tab_id: tab_id.clone(),
            session_id: session_id.to_string(),
            was_parked,
            armed: true,
        };

        // 若目标页处于 Parked 省电停泊态，短暂唤醒合成器/rAF 避免等待超时，结束后恢复。
        if was_parked {
            let _ = engine.set_tab_visible(tab_id, true).await;
        }

        let eng_for_op = engine.clone();
        let result = tokio::select! {
            _ = action_cancel.cancelled() => {
                let guard = self.inner.lock().await;
                if guard.tabs.get(tab_id).is_some_and(|rt| rt.lease.is_user_takeover()) {
                    Err(ActuatorAbortReason::UserTakeover { reason: None }.to_string())
                } else {
                    Err(ActuatorAbortReason::UserStop.to_string())
                }
            }
            res = f(eng_for_op) => res,
        };

        lease_guard.armed = false;
        let (still_parked, snap_end) = {
            let mut guard = self.inner.lock().await;
            let mut parked_now = false;
            if let Some(rt) = guard.tabs.get_mut(tab_id) {
                rt.lease.release_agent(session_id);
                parked_now = rt.record.lifecycle == TabLifecycleState::Parked;
            }
            (parked_now, Self::build_snapshot_locked(&guard))
        };
        if was_parked && still_parked {
            let _ = engine.set_tab_visible(tab_id, false).await;
        }
        self.broadcast_snapshot(agent, snap_end);
        result
    }

    /// 读取当前标签页引擎与标签页句柄（供交互接口与策略校验使用）。
    pub async fn active_engine_and_tab(
        &self,
        tab_id: Option<&BrowserTabId>,
    ) -> Option<(Arc<dyn BrowserEngine>, BrowserTabId)> {
        let guard = self.inner.lock().await;
        let engine = guard.engine.clone()?;
        let tid = tab_id
            .cloned()
            .or_else(|| guard.active_tab.clone())
            .or_else(|| guard.tab_order.first().cloned())?;
        Some((engine, tid))
    }
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
#[path = "actuator_tests.rs"]
mod tests;
