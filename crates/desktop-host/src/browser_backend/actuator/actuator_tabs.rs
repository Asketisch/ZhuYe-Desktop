//! `BrowserActuator` 的多标签页管理、`USER_TAKEOVER` / `USER_STOP` 接管与停泊/关闭方法。

use tokio_util::sync::CancellationToken;
use zhuye_browser_ipc::{BrowserTabId, BrowserTabSnapshot, TabLifecycleState};

use super::{BrowserActuator, TabRuntime, now_ms};
use crate::domain::browser::BrowserWorkbenchSnapshot;
use crate::domain::browser::lease::TabLease;
use crate::domain::browser::tab::{
    DEFAULT_VIEWPORT, MAX_OPEN_TABS, TabRecord, pick_next_active_tab,
};

impl BrowserActuator {
    /// 新建受控标签页并设为激活态（支持自动停泊先前激活标签页）。
    pub async fn open_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        session_id: Option<String>,
        initial_url: Option<&str>,
    ) -> Result<BrowserTabSnapshot, String> {
        let validated_url = match initial_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => {
                let policy = self.policy().await;
                Some(crate::browser_backend::nav::normalize_and_validate_url(
                    raw, &policy,
                )?)
            }
            None => None,
        };
        let (engine, _) = self.ensure_ready(agent, validated_url.as_deref()).await?;
        let (prev_active, tab_id, count) = {
            let mut guard = self.inner.lock().await;
            if guard.tab_order.len() >= MAX_OPEN_TABS {
                return Err(format!("已达最大标签页上限（{MAX_OPEN_TABS}）"));
            }
            let seq = guard.next_tab_seq;
            guard.next_tab_seq += 1;
            let tid = BrowserTabId::new(format!("tab-{seq}"));
            let prev = guard.active_tab.clone();
            (prev, tid, guard.tab_order.len())
        };

        let url = validated_url.as_deref().unwrap_or("about:blank");
        engine
            .create_tab(&tab_id, Some(url), DEFAULT_VIEWPORT, 1.0)
            .await?;

        if let Some(prev_id) = prev_active.as_ref().filter(|_| count > 0) {
            let _ = engine.set_tab_visible(prev_id, false).await;
        }

        let (tab_snap, workbench_snap) = {
            let mut guard = self.inner.lock().await;
            if let Some(prev_id) = prev_active
                && let Some(prev_rt) = guard.tabs.get_mut(&prev_id)
            {
                prev_rt.record.lifecycle = TabLifecycleState::Parked;
            }
            let rec = TabRecord::new(
                tab_id.clone(),
                session_id,
                url.to_string(),
                DEFAULT_VIEWPORT,
                engine.kind(),
            );
            let tab_snap = rec.to_snapshot(TabLease::Idle.to_dto());
            guard.tabs.insert(tab_id.clone(), TabRuntime::new(rec));
            guard.tab_order.push(tab_id.clone());
            guard.active_tab = Some(tab_id);
            (tab_snap, Self::build_snapshot_locked(&guard))
        };
        self.broadcast_snapshot(agent, workbench_snap);
        Ok(tab_snap)
    }

    /// 激活指定标签页（自动停泊其它可见标签页，零重载瞬时切回）。
    pub async fn activate_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let (engine, prev_id) = {
            let guard = self.inner.lock().await;
            if !guard.tabs.contains_key(tab_id) {
                return Err(format!("标签页不存在: {tab_id}"));
            }
            (guard.engine.clone(), guard.active_tab.clone())
        };
        if let Some(eng) = engine {
            if let Some(prev) = prev_id.as_ref().filter(|p| *p != tab_id) {
                let _ = eng.set_tab_visible(prev, false).await;
            }
            let _ = eng.set_tab_visible(tab_id, true).await;
        }
        let snap = {
            let mut guard = self.inner.lock().await;
            for (id, rt) in &mut guard.tabs {
                rt.record.lifecycle = if id == tab_id {
                    TabLifecycleState::Active
                } else {
                    TabLifecycleState::Parked
                };
            }
            guard.active_tab = Some(tab_id.clone());
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 停泊所有或指定标签页（面板收起省电，CDP 与页面状态常驻后台）。
    pub async fn park_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: Option<&BrowserTabId>,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let (engine, targets) = {
            let guard = self.inner.lock().await;
            let list: Vec<BrowserTabId> = match tab_id {
                Some(id) => vec![id.clone()],
                None => guard.tab_order.clone(),
            };
            (guard.engine.clone(), list)
        };
        if let Some(eng) = engine {
            for id in &targets {
                let _ = eng.set_tab_visible(id, false).await;
            }
        }
        let snap = {
            let mut guard = self.inner.lock().await;
            for id in &targets {
                if let Some(rt) = guard.tabs.get_mut(id) {
                    rt.record.lifecycle = TabLifecycleState::Parked;
                }
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 关闭指定标签页；若为最后一个则同步清理实例或留空状态。
    pub async fn close_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: &BrowserTabId,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let (engine, next_active) = {
            let mut guard = self.inner.lock().await;
            if let Some(rt) = guard.tabs.get(tab_id) {
                rt.action_cancel.cancel();
            }
            let next = pick_next_active_tab(&guard.tab_order, tab_id);
            guard.tabs.remove(tab_id);
            guard.tab_order.retain(|id| id != tab_id);
            if guard.active_tab.as_ref() == Some(tab_id) {
                guard.active_tab = next.clone();
            }
            (guard.engine.clone(), guard.active_tab.clone())
        };
        if let Some(eng) = engine {
            let _ = eng.close_tab(tab_id).await;
            if let Some(next_id) = next_active.as_ref() {
                let _ = eng.set_tab_visible(next_id, true).await;
            }
        }
        let snap = {
            let mut guard = self.inner.lock().await;
            if let Some(next_id) = guard.active_tab.clone()
                && let Some(rt) = guard.tabs.get_mut(&next_id)
            {
                rt.record.lifecycle = TabLifecycleState::Active;
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 用户点击「接管（Take Over）」：立刻中止在途 Agent 动作并锁定控制权归属用户。
    pub async fn take_over_tab(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: Option<&BrowserTabId>,
        reason: Option<String>,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let snap = {
            let mut guard = self.inner.lock().await;
            let target = tab_id
                .cloned()
                .or_else(|| guard.active_tab.clone())
                .ok_or_else(|| "当前没有可接管的标签页".to_string())?;
            let rt = guard
                .tabs
                .get_mut(&target)
                .ok_or_else(|| format!("标签页不存在: {target}"))?;
            rt.action_cancel.cancel();
            rt.action_cancel = CancellationToken::new();
            rt.lease.trigger_user_takeover(reason, now_ms());
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 用户点击「交还控制权给 Agent」。
    pub async fn release_takeover(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: Option<&BrowserTabId>,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let snap = {
            let mut guard = self.inner.lock().await;
            let target = tab_id
                .cloned()
                .or_else(|| guard.active_tab.clone())
                .ok_or_else(|| "当前没有激活的标签页".to_string())?;
            if let Some(rt) = guard.tabs.get_mut(&target) {
                rt.lease.release_user_takeover();
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 用户点击「停止」：中止 Agent 当前操作但不进入接管锁定。
    pub async fn stop_agent_action(
        &self,
        agent: &crate::state::MinimalAgent,
        tab_id: Option<&BrowserTabId>,
    ) -> Result<BrowserWorkbenchSnapshot, String> {
        let snap = {
            let mut guard = self.inner.lock().await;
            let target = tab_id
                .cloned()
                .or_else(|| guard.active_tab.clone())
                .ok_or_else(|| "当前没有激活的标签页".to_string())?;
            if let Some(rt) = guard.tabs.get_mut(&target) {
                rt.action_cancel.cancel();
                rt.action_cancel = CancellationToken::new();
                rt.lease.trigger_user_stop();
            }
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        Ok(snap)
    }

    /// 停止浏览器引擎并释放所有标签页。
    pub async fn stop_all(&self, agent: &crate::state::MinimalAgent) -> BrowserWorkbenchSnapshot {
        let (engine, ev_cancel) = {
            let mut guard = self.inner.lock().await;
            for rt in guard.tabs.values() {
                rt.action_cancel.cancel();
            }
            guard.tabs.clear();
            guard.tab_order.clear();
            guard.active_tab = None;
            (guard.engine.take(), guard.events_task_cancel.take())
        };
        if let Some(c) = ev_cancel {
            c.cancel();
        }
        if let Some(eng) = engine {
            eng.shutdown().await;
        }
        let snap = {
            let guard = self.inner.lock().await;
            Self::build_snapshot_locked(&guard)
        };
        self.broadcast_snapshot(agent, snap.clone());
        snap
    }
}
