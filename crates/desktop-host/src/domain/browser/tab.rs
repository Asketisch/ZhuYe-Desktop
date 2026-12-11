//! 多标签页与停泊（Parked）生命周期领域模型。

use std::collections::HashMap;

pub use zhuye_browser_ipc::{
    BrowserEngineKind, BrowserTabId, BrowserTabSnapshot, LeaseStateDto, TabLifecycleState,
};

/// 浏览器默认视口逻辑尺寸（桌面端 1280x800）。
pub const DEFAULT_VIEWPORT: (u32, u32) = (1280, 800);

/// 单个浏览器同时保留的默认最大标签页数量（防内存无界增长）。
pub const MAX_OPEN_TABS: usize = 16;

/// 标签页核心元数据记录（纯数据结构，由外层 `BrowserActuator` 持有并发锁）。
#[derive(Debug, Clone)]
pub struct TabRecord {
    /// 标签页 ID。
    pub tab_id: BrowserTabId,
    /// 关联发起会话 ID（若有）。
    pub session_id: Option<String>,
    /// 当前主文档 URL。
    pub url: String,
    /// 当前页面标题。
    pub title: String,
    /// 生命周期状态（激活或停泊）。
    pub lifecycle: TabLifecycleState,
    /// 当前视口逻辑尺寸。
    pub viewport: (u32, u32),
    /// 是否可后退。
    pub can_go_back: bool,
    /// 是否可前进。
    pub can_go_forward: bool,
    /// 页面加载态。
    pub loading: bool,
    /// 承载引擎类型。
    pub engine_kind: BrowserEngineKind,
}

impl TabRecord {
    /// 构造新建标签页的初始记录。
    pub fn new(
        tab_id: BrowserTabId,
        session_id: Option<String>,
        initial_url: String,
        viewport: (u32, u32),
        engine_kind: BrowserEngineKind,
    ) -> Self {
        Self {
            tab_id,
            session_id,
            url: initial_url,
            title: String::new(),
            lifecycle: TabLifecycleState::Active,
            viewport,
            can_go_back: false,
            can_go_forward: false,
            loading: false,
            engine_kind,
        }
    }

    /// 结合最新租约快照投影为对外 DTO。
    pub fn to_snapshot(&self, lease: LeaseStateDto) -> BrowserTabSnapshot {
        BrowserTabSnapshot {
            tab_id: self.tab_id.clone(),
            session_id: self.session_id.clone(),
            url: self.url.clone(),
            title: self.title.clone(),
            lifecycle: self.lifecycle,
            lease,
            viewport: self.viewport,
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            loading: self.loading,
            engine_kind: self.engine_kind,
        }
    }
}

/// 关闭某标签页后选择下一个激活目标（优先相邻右侧，次选左侧）。
pub fn pick_next_active_tab(order: &[BrowserTabId], closed: &BrowserTabId) -> Option<BrowserTabId> {
    let idx = order.iter().position(|id| id == closed)?;
    if order.len() <= 1 {
        return None;
    }
    if idx + 1 < order.len() {
        Some(order[idx + 1].clone())
    } else {
        Some(order[idx - 1].clone())
    }
}

/// 将指定会话绑定到最匹配的标签页（优先该会话创建且仍存活的 Tab，次选当前激活 Tab）。
pub fn resolve_tab_for_session(
    tabs: &HashMap<BrowserTabId, TabRecord>,
    order: &[BrowserTabId],
    active_tab: Option<&BrowserTabId>,
    requested_tab_id: Option<&str>,
    session_id: Option<&str>,
) -> Option<BrowserTabId> {
    if let Some(req) = requested_tab_id {
        let candidate = BrowserTabId::new(req);
        if tabs.contains_key(&candidate) {
            return Some(candidate);
        }
        return None;
    }
    if let Some(sid) = session_id
        && let Some(found) = order
            .iter()
            .find(|id| tabs.get(*id).and_then(|t| t.session_id.as_deref()) == Some(sid))
    {
        return Some(found.clone());
    }
    active_tab
        .filter(|id| tabs.contains_key(*id))
        .cloned()
        .or_else(|| order.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_next_active_tab_selects_neighbor() {
        let t1 = BrowserTabId::new("t1");
        let t2 = BrowserTabId::new("t2");
        let t3 = BrowserTabId::new("t3");
        let order = vec![t1.clone(), t2.clone(), t3.clone()];
        assert_eq!(pick_next_active_tab(&order, &t1), Some(t2.clone()));
        assert_eq!(pick_next_active_tab(&order, &t2), Some(t3.clone()));
        assert_eq!(pick_next_active_tab(&order, &t3), Some(t2));
        assert_eq!(pick_next_active_tab(std::slice::from_ref(&t1), &t1), None);
    }

    #[test]
    fn resolve_tab_prefers_explicit_then_session_then_active() {
        let t1 = BrowserTabId::new("t1");
        let t2 = BrowserTabId::new("t2");
        let mut tabs = HashMap::new();
        tabs.insert(
            t1.clone(),
            TabRecord::new(
                t1.clone(),
                Some("s1".into()),
                "about:blank".into(),
                DEFAULT_VIEWPORT,
                BrowserEngineKind::ExternalCdp,
            ),
        );
        tabs.insert(
            t2.clone(),
            TabRecord::new(
                t2.clone(),
                Some("s2".into()),
                "about:blank".into(),
                DEFAULT_VIEWPORT,
                BrowserEngineKind::ExternalCdp,
            ),
        );
        let order = vec![t1.clone(), t2.clone()];

        assert_eq!(
            resolve_tab_for_session(&tabs, &order, Some(&t1), Some("t2"), Some("s1")),
            Some(t2.clone())
        );
        assert_eq!(
            resolve_tab_for_session(&tabs, &order, Some(&t1), None, Some("s2")),
            Some(t2)
        );
        assert_eq!(
            resolve_tab_for_session(&tabs, &order, Some(&t1), None, Some("unknown")),
            Some(t1)
        );
        assert_eq!(
            resolve_tab_for_session(&tabs, &order, None, Some("missing"), None),
            None
        );
    }
}
