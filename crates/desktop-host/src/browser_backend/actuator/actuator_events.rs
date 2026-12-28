//! `BrowserActuator` 的快照构建、事件流消费、诊断缓存与状态广播逻辑。

use std::sync::Arc;

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::{BrowserEngineKind, BrowserTabId};

use super::actuator_diag::apply_diag_event;
use super::{ActuatorInner, BrowserActuator, MAX_LOG_ENTRIES};
use crate::HostPlatformSink;
use crate::browser_backend::cdp_diagnostics::{
    CdpDiagEvent, build_fetch_resolution, match_route_rule,
};
use crate::browser_backend::engine::EngineEvent;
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

    /// 发起导航前立即标记标签页处于加载态并广播快照（确保 Enter/点击提交首帧即有加载反馈）。
    pub async fn mark_tab_loading(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
        pending_url: Option<&str>,
    ) {
        let snap = {
            let mut guard = self.inner.lock().await;
            if let Some(rt) = guard.tabs.get_mut(tab_id) {
                rt.record.loading = true;
                if let Some(u) = pending_url.map(str::trim).filter(|s| !s.is_empty()) {
                    rt.record.url = u.to_string();
                }
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap);
    }

    /// 导航/刷新完成后更新元信息；外部 CDP 引擎下补抓一帧静态快照兜底无头 Screencast 合并丢帧。
    pub async fn sync_after_navigation(
        &self,
        agent: &crate::state::MinimalAgent,
        engine: &dyn crate::browser_backend::engine::BrowserEngine,
        tab_id: &BrowserTabId,
        meta: crate::browser_backend::driver::PageMeta,
    ) {
        self.update_tab_meta(agent, tab_id, meta).await;
        if engine.kind() == BrowserEngineKind::ExternalCdp
            && let Some(sink) = agent.platform_sink()
            && let Ok(shot) = engine
                .send_cdp(
                    tab_id,
                    "Page.captureScreenshot",
                    serde_json::json!({ "format": "jpeg", "quality": 82 }),
                )
                .await
            && let Some(b64) = shot.get("data").and_then(serde_json::Value::as_str)
            && !b64.is_empty()
        {
            crate::browser_backend::page::push_screencast_frame(sink.as_ref(), tab_id, b64);
        }
    }

    /// 更新标签页导航元信息（URL / 标题 / 前进后退）。
    pub async fn update_tab_meta(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
        meta: crate::browser_backend::driver::PageMeta,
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

    pub(in crate::browser_backend) fn spawn_event_loop(
        &self,
        mut rx: mpsc::Receiver<EngineEvent>,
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

    pub(in crate::browser_backend) fn broadcast_snapshot(
        &self,
        agent: &crate::state::MinimalAgent,
        snap: BrowserWorkbenchSnapshot,
    ) {
        if let Some(sink) = agent.platform_sink() {
            sink.emit_browser_state(snap);
        }
    }

    pub(in crate::browser_backend) fn build_snapshot_locked(
        guard: &ActuatorInner,
    ) -> BrowserWorkbenchSnapshot {
        let exe = std::env::current_exe().ok();
        let cef_runtime = detect_cef_runtime_status(exe.as_deref(), None, false);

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
        let playwright_cli =
            crate::browser_backend::playwright_cli_installer::quick_playwright_cli_status(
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
            message: guard.last_fault_message.clone(),
            ime_bounds,
        }
    }
}

pub(in crate::browser_backend) fn apply_engine_event(guard: &mut ActuatorInner, ev: EngineEvent) {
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
            guard.last_fault_message = Some(message);
            // 修复原因/依据：Sidecar 断链或引擎进程崩溃后必须回收死句柄与事件任务，否则 ensure_ready 快速路径将永久返回死句柄。
            if tab_id.is_none() {
                if let Some(cancel) = guard.events_task_cancel.take() {
                    cancel.cancel();
                }
                guard.engine = None;
                guard.tabs.clear();
                guard.tab_order.clear();
                guard.active_tab = None;
                guard.ime_bounds = None;
            }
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
    Arc<dyn crate::browser_backend::engine::BrowserEngine>,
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
