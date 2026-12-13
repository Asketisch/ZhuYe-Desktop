//! `BrowserActuator` 的快照构建、事件流消费、诊断缓存与状态广播逻辑。

use std::sync::Arc;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId};

use super::actuator::{ActuatorInner, BrowserActuator, MAX_LOG_ENTRIES};
use super::actuator_diag::apply_diag_event;
use super::cdp_diagnostics::{CdpDiagEvent, build_fetch_resolution, match_route_rule};
use super::engine::EngineEvent;
use crate::HostPlatformSink;
use crate::domain::browser::BrowserWorkbenchSnapshot;
use crate::domain::browser::runtime_manifest::detect_cef_runtime_status;
use crate::domain::browser::snapshot::{AxRefEntry, AxSnapshot};

impl BrowserActuator {
    /// 缓存标签页最新可及性快照，并同步页面元信息（URL/Title）。
    pub async fn store_tab_snapshot(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
        ax: AxSnapshot,
        url: Option<String>,
        title: Option<String>,
    ) {
        let snap = {
            let mut guard = self.inner.lock().await;
            if let Some(rt) = guard.tabs.get_mut(tab_id) {
                rt.last_snapshot = Some(ax);
                if let Some(u) = url.filter(|s| !s.is_empty()) {
                    rt.record.url = u;
                }
                if let Some(t) = title.filter(|s| !s.is_empty()) {
                    rt.record.title = t;
                }
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap);
    }

    /// 更新标签页导航元信息（URL / 标题 / 前进后退）。
    pub async fn update_tab_meta(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
        meta: super::driver::PageMeta,
    ) {
        let snap = {
            let mut guard = self.inner.lock().await;
            if let Some(rt) = guard.tabs.get_mut(tab_id) {
                if !meta.url.is_empty() {
                    rt.record.url = meta.url;
                }
                if !meta.title.is_empty() {
                    rt.record.title = meta.title;
                }
                rt.record.can_go_back = meta.can_go_back;
                rt.record.can_go_forward = meta.can_go_forward;
                rt.record.loading = false;
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap);
    }

    /// 读取标签页最近缓存的可及性元素条目及所属页面 URL。
    pub async fn cached_ref_and_url(
        &self,
        tab_id: &BrowserTabId,
        ref_id: &str,
    ) -> Result<(AxRefEntry, String), String> {
        let guard = self.inner.lock().await;
        let rt = guard
            .tabs
            .get(tab_id)
            .ok_or_else(|| format!("标签页不存在: {tab_id}"))?;
        let snap = rt
            .last_snapshot
            .as_ref()
            .ok_or_else(|| "尚未拍摄可及性快照，请先调用 browser_snapshot".to_string())?;
        let entry = snap.resolve_ref(ref_id).cloned().ok_or_else(|| {
            format!("引用 {ref_id} 在当前快照中不存在，请先重新调用 browser_snapshot")
        })?;
        Ok((entry, rt.record.url.clone()))
    }

    /// 读取标签页最近的控制台/网络错误摘要。
    pub async fn diagnostics(&self, tab_id: &BrowserTabId) -> (Vec<String>, Vec<String>) {
        let guard = self.inner.lock().await;
        guard
            .tabs
            .get(tab_id)
            .map(|rt| {
                (
                    rt.console_logs.iter().cloned().collect(),
                    rt.network_errors.iter().cloned().collect(),
                )
            })
            .unwrap_or_default()
    }

    /// 更新 CEF 安装进度提示并广播。
    pub async fn set_cef_install_progress(
        &self,
        agent: &crate::state::MinimalAgent,
        pct: Option<u8>,
        message: Option<String>,
    ) {
        self.set_cef_install_status(agent, pct, None, None, message)
            .await;
    }

    /// 更新含镜像名称与瞬时速率的 CEF 安装状态并广播。
    pub async fn set_cef_install_status(
        &self,
        agent: &crate::state::MinimalAgent,
        pct: Option<u8>,
        mirror: Option<String>,
        speed_kbps: Option<u64>,
        message: Option<String>,
    ) {
        self.set_cef_install_state(agent, pct, mirror, speed_kbps, false, message)
            .await;
    }

    /// 写入 CEF 安装失败错误状态并广播。
    pub async fn set_cef_install_error(
        &self,
        agent: &crate::state::MinimalAgent,
        error_message: String,
    ) {
        self.set_cef_install_state(agent, None, None, None, true, Some(error_message))
            .await;
    }

    async fn set_cef_install_state(
        &self,
        agent: &crate::state::MinimalAgent,
        pct: Option<u8>,
        mirror: Option<String>,
        speed_kbps: Option<u64>,
        has_error: bool,
        message: Option<String>,
    ) {
        let snap = {
            let mut guard = self.inner.lock().await;
            guard.cef_install_progress = pct;
            guard.cef_install_mirror = mirror;
            guard.cef_install_speed_kbps = speed_kbps;
            guard.cef_install_error = has_error;
            guard.cef_install_message = message;
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap);
    }

    /// 设置引擎偏好并在当前空闲或重建时生效；若已有标签页则保留 URL 热切换重连。
    pub async fn switch_engine_preference(
        &self,
        agent: &crate::state::MinimalAgent,
        preferred: BrowserEngineKind,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let urls: Vec<String> = {
            let mut guard = self.inner.lock().await;
            guard.preferred_engine = Some(preferred);
            guard
                .tab_order
                .iter()
                .filter_map(|id| guard.tabs.get(id))
                .map(|rt| rt.record.url.clone())
                .collect()
        };
        if urls.is_empty() {
            let snap = self.snapshot().await;
            self.broadcast_snapshot(agent, snap.clone());
            return Ok(snap);
        }
        let _ = self.stop_all(agent).await;
        for (idx, url) in urls.into_iter().enumerate() {
            let target = (!url.is_empty()).then_some(url.as_str());
            if idx == 0 {
                self.ensure_ready(agent, target).await?;
            } else {
                self.open_tab(agent, None, target).await?;
            }
        }
        Ok(self.snapshot().await)
    }

    pub(super) fn spawn_event_loop(
        &self,
        mut rx: mpsc::UnboundedReceiver<EngineEvent>,
        sink: Arc<dyn HostPlatformSink>,
        cancel: CancellationToken,
    ) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    ev = rx.recv() => {
                        let Some(ev) = ev else { break; };
                        let (snap, fetch_reply) = {
                            let mut guard = inner.lock().await;
                            let reply = plan_fetch_reply(&guard, &ev);
                            apply_engine_event(&mut guard, ev);
                            (Self::build_snapshot_locked(&guard), reply)
                        };
                        if let Some((eng, tid, sid, method, params)) = fetch_reply {
                            tokio::spawn(async move {
                                let _ = eng.send_cdp_session(&tid, sid.as_deref(), method, params).await;
                            });
                        }
                        sink.emit_browser_state(snap);
                    }
                }
            }
        });
    }

    pub(super) fn broadcast_snapshot(
        &self,
        agent: &crate::state::MinimalAgent,
        snap: BrowserWorkbenchSnapshot,
    ) {
        if let Some(sink) = agent.platform_sink() {
            sink.emit_browser_state(snap);
        }
    }

    pub(super) fn build_snapshot_locked(guard: &ActuatorInner) -> BrowserWorkbenchSnapshot {
        let exe = std::env::current_exe().ok();
        let cef_runtime = detect_cef_runtime_status(
            exe.as_deref(),
            guard.cef_install_progress,
            guard.cef_install_message.clone(),
            guard.cef_install_mirror.clone(),
            guard.cef_install_speed_kbps,
            guard.cef_install_error,
        );

        let tabs = guard
            .tab_order
            .iter()
            .filter_map(|id| guard.tabs.get(id))
            .map(|rt| rt.record.to_snapshot(rt.lease.to_dto()))
            .collect::<Vec<_>>();
        let engine_kind = guard
            .engine
            .as_ref()
            .map(|e| e.kind())
            .unwrap_or(BrowserEngineKind::ExternalCdp);
        let playwright_cli = super::playwright_cli_installer::quick_playwright_cli_status(
            guard.pw_install_busy,
            guard.pw_install_error,
            guard.pw_install_message.clone(),
        );
        let ime_bounds = guard
            .ime_bounds
            .as_ref()
            .and_then(|(tid, rect)| (guard.active_tab.as_ref() == Some(tid)).then_some(*rect));
        BrowserWorkbenchSnapshot {
            engine_kind,
            running: guard.engine.is_some() && !tabs.is_empty(),
            active_tab_id: guard.active_tab.clone(),
            tabs,
            downloads: guard.downloads.clone(),
            cef_runtime,
            playwright_cli,
            message: None,
            ime_bounds,
        }
    }
}

pub(super) fn apply_engine_event(guard: &mut ActuatorInner, ev: EngineEvent) {
    match ev {
        EngineEvent::TabStateChanged {
            tab_id,
            url,
            title,
            can_go_back,
            can_go_forward,
            loading,
        } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                if let Some(u) = url {
                    rt.record.url = u;
                }
                if let Some(t) = title {
                    rt.record.title = t;
                }
                if let Some(b) = can_go_back {
                    rt.record.can_go_back = b;
                }
                if let Some(f) = can_go_forward {
                    rt.record.can_go_forward = f;
                }
                if let Some(l) = loading {
                    rt.record.loading = l;
                }
            }
        }
        EngineEvent::ConsoleLog {
            tab_id,
            level,
            text,
        } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                if rt.console_logs.len() >= MAX_LOG_ENTRIES {
                    rt.console_logs.pop_front();
                }
                rt.console_logs.push_back(format!("[{level}] {text}"));
            }
        }
        EngineEvent::NetworkError {
            tab_id,
            url,
            status,
            detail,
        } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                if rt.network_errors.len() >= MAX_LOG_ENTRIES {
                    rt.network_errors.pop_front();
                }
                rt.network_errors
                    .push_back(format!("HTTP {status} {detail}: {url}"));
            }
        }
        EngineEvent::DownloadUpdated { item } => {
            if let Some(existing) = guard.downloads.iter_mut().find(|d| d.id == item.id) {
                *existing = item;
            } else {
                guard.downloads.insert(0, item);
                guard.downloads.truncate(50);
            }
        }
        EngineEvent::EngineFault { tab_id, message } => {
            tracing::warn!(target: "zhuye_browser", ?tab_id, %message, "浏览器引擎运行事件");
        }
        EngineEvent::ImeBoundsChanged {
            tab_id,
            x,
            y,
            width,
            height,
        } => {
            guard.ime_bounds = Some((tab_id, [x, y, width, height]));
        }
        EngineEvent::Diagnostics(diag) => apply_diag_event(guard, diag),
    }
}

type FetchDispatchTask = (
    Arc<dyn super::engine::BrowserEngine>,
    BrowserTabId,
    Option<String>,
    &'static str,
    serde_json::Value,
);

fn plan_fetch_reply(guard: &ActuatorInner, ev: &EngineEvent) -> Option<FetchDispatchTask> {
    let EngineEvent::Diagnostics(CdpDiagEvent::FetchPaused {
        tab_id,
        pause_id,
        session_id,
        url,
    }) = ev
    else {
        return None;
    };
    let eng = guard.engine.clone()?;
    let matched = guard
        .tabs
        .get(tab_id)
        .and_then(|rt| match_route_rule(&rt.route_rules, url));
    let (method, params) = build_fetch_resolution(pause_id, matched);
    Some((eng, tab_id.clone(), session_id.clone(), method, params))
}
