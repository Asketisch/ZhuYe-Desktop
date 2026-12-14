//! `BrowserActuator` 诊断缓冲（Console/Network/OOPIF/Fetch Route）查询与事件归约辅助模块。

use zhuye_browser_ipc::BrowserTabId;

use super::{ActuatorInner, BrowserActuator, MAX_LOG_ENTRIES};
use crate::browser_backend::cdp_diagnostics::{
    CdpDiagEvent, ConsoleEntry, NetworkEntry, RouteRule, SubframeTarget, now_epoch_ms,
};

impl BrowserActuator {
    /// 按级别与数量查询结构化控制台日志/异常堆栈（支持可选清空）。
    pub async fn query_console(
        &self,
        tab_id: &BrowserTabId,
        level_filter: &str,
        limit: usize,
        clear: bool,
    ) -> Vec<ConsoleEntry> {
        let mut guard = self.inner.lock().await;
        let Some(rt) = guard.tabs.get_mut(tab_id) else {
            return Vec::new();
        };
        let list: Vec<ConsoleEntry> = rt
            .console_entries
            .iter()
            .filter(|e| level_filter == "all" || e.level.eq_ignore_ascii_case(level_filter))
            .rev()
            .take(limit.max(1))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if clear {
            rt.console_entries.clear();
            rt.console_logs.clear();
        }
        list
    }

    /// 查询结构化网络请求历史（支持 URL 子串、最小状态码、仅失败筛选）。
    pub async fn query_network(
        &self,
        tab_id: &BrowserTabId,
        url_contains: Option<&str>,
        status_min: Option<i64>,
        failed_only: bool,
        limit: usize,
    ) -> Vec<NetworkEntry> {
        let guard = self.inner.lock().await;
        let Some(rt) = guard.tabs.get(tab_id) else {
            return Vec::new();
        };
        rt.network_entries
            .iter()
            .filter(|n| {
                url_contains.is_none_or(|sub| n.url.contains(sub))
                    && status_min.is_none_or(|min| n.status.is_some_and(|s| s >= min))
                    && (!failed_only || n.failed || n.status.is_some_and(|s| s >= 400))
            })
            .rev()
            .take(limit.max(1))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    /// 检查标签页是否达到网络空闲（无在途请求且距上次网络活动超过 `quiet_ms`）。
    pub async fn is_network_idle(&self, tab_id: &BrowserTabId, quiet_ms: u64) -> bool {
        let guard = self.inner.lock().await;
        let Some(rt) = guard.tabs.get(tab_id) else {
            return true;
        };
        rt.inflight_requests.is_empty()
            && now_epoch_ms().saturating_sub(rt.last_network_activity_ms) >= quiet_ms
    }

    /// 列出已附着的跨域子帧（OOPIF）。
    pub async fn subframes_of(&self, tab_id: &BrowserTabId) -> Vec<SubframeTarget> {
        self.inner
            .lock()
            .await
            .tabs
            .get(tab_id)
            .map(|rt| rt.subframes.clone())
            .unwrap_or_default()
    }

    /// 解析 `frame_id`（`sessionId`、`targetId` 或 URL 子串）到 CDP 扁平 `sessionId`。
    pub async fn resolve_subframe_session(
        &self,
        tab_id: &BrowserTabId,
        frame_selector: Option<&str>,
    ) -> Result<Option<String>, String> {
        let Some(raw) = frame_selector
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "main")
        else {
            return Ok(None);
        };
        let guard = self.inner.lock().await;
        let rt = guard
            .tabs
            .get(tab_id)
            .ok_or_else(|| format!("标签页不存在: {tab_id}"))?;
        rt.subframes
            .iter()
            .find(|sf| sf.session_id == raw || sf.target_id == raw || sf.url.contains(raw))
            .map(|sf| Some(sf.session_id.clone()))
            .ok_or_else(|| format!("未找到匹配子帧 {raw}，请先调 browser_snapshot 确认已挂载子帧"))
    }

    /// 添加/删除/清空标签页 Fetch 拦截规则，并返回更新后的规则列表。
    pub async fn update_route_rules(
        &self,
        tab_id: &BrowserTabId,
        add_rule: Option<RouteRule>,
        remove_id: Option<&str>,
        clear_all: bool,
    ) -> Result<Vec<RouteRule>, String> {
        let mut guard = self.inner.lock().await;
        let rt = guard
            .tabs
            .get_mut(tab_id)
            .ok_or_else(|| format!("标签页不存在: {tab_id}"))?;
        if clear_all {
            rt.route_rules.clear();
        }
        if let Some(id) = remove_id {
            rt.route_rules.retain(|r| r.id != id);
        }
        if let Some(rule) = add_rule {
            rt.route_rules.retain(|r| r.id != rule.id);
            rt.route_rules.push(rule);
        }
        Ok(rt.route_rules.clone())
    }
}

pub(in crate::browser_backend) fn apply_diag_event(guard: &mut ActuatorInner, diag: CdpDiagEvent) {
    let now = now_epoch_ms();
    match diag {
        CdpDiagEvent::Console { tab_id, entry } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                if rt.console_entries.len() >= MAX_LOG_ENTRIES {
                    rt.console_entries.pop_front();
                }
                rt.console_entries.push_back(entry);
            }
        }
        CdpDiagEvent::NetworkStarted { tab_id, entry } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.last_network_activity_ms = now;
                rt.inflight_requests.insert(entry.request_id.clone());
                if rt.network_entries.len() >= MAX_LOG_ENTRIES {
                    rt.network_entries.pop_front();
                }
                rt.network_entries.push_back(entry);
            }
        }
        CdpDiagEvent::NetworkResponse {
            tab_id,
            request_id,
            status,
            status_text,
            mime_type,
        } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.last_network_activity_ms = now;
                if let Some(item) = rt
                    .network_entries
                    .iter_mut()
                    .rfind(|n| n.request_id == request_id)
                {
                    item.status = Some(status);
                    item.status_text = status_text;
                    item.mime_type = mime_type;
                }
            }
        }
        CdpDiagEvent::NetworkFinished { tab_id, request_id } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.last_network_activity_ms = now;
                rt.inflight_requests.remove(&request_id);
                if let Some(item) = rt
                    .network_entries
                    .iter_mut()
                    .rfind(|n| n.request_id == request_id)
                {
                    item.finished_at_ms = Some(now);
                }
            }
        }
        CdpDiagEvent::NetworkFailed {
            tab_id,
            request_id,
            error_text,
        } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.last_network_activity_ms = now;
                rt.inflight_requests.remove(&request_id);
                if let Some(item) = rt
                    .network_entries
                    .iter_mut()
                    .rfind(|n| n.request_id == request_id)
                {
                    item.failed = true;
                    item.error_text = Some(error_text);
                    item.finished_at_ms = Some(now);
                }
            }
        }
        CdpDiagEvent::SubframeAttached { tab_id, subframe } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.subframes.retain(|s| s.session_id != subframe.session_id);
                rt.subframes.push(subframe);
            }
        }
        CdpDiagEvent::SubframeDetached { tab_id, session_id } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                rt.subframes.retain(|s| s.session_id != session_id);
            }
        }
        CdpDiagEvent::FetchPaused { .. } => {}
        CdpDiagEvent::PopupRequested { tab_id, url } => {
            if let Some(rt) = guard.tabs.get_mut(&tab_id) {
                if rt.console_entries.len() >= MAX_LOG_ENTRIES {
                    rt.console_entries.pop_front();
                }
                rt.console_entries.push_back(ConsoleEntry {
                    timestamp_ms: now,
                    level: "info".into(),
                    text: format!("拦截到弹窗请求 (window.open): {url}"),
                    source: None,
                });
            }
        }
    }
}
