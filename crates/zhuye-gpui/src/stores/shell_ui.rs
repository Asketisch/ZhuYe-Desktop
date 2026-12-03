//! Harness 桌面壳层 UI 状态管理（对齐 `src/stores/shellUi.ts`）。

use gpui_kit::{Context, Global};
use serde::{Deserialize, Serialize};

use crate::stores::preferences::{PersistedShellUi, PreferencesStore};

pub const DOCK_WIDTH_MIN: u32 = 280;
pub const DOCK_WIDTH_MAX: u32 = 960;
pub const TERM_HEIGHT_MIN: u32 = 120;
pub const TERM_HEIGHT_MAX: u32 = 520;

/// 右侧 Dock 可容纳的面板类型（仅 `Files` 允许多标签实例）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DockTabKind {
    Inspector,
    Review,
    Files,
    Browser,
    Agents,
    Usage,
    Plan,
    Leaderboards,
    NewTab,
}

impl DockTabKind {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "review" => Self::Review,
            "files" => Self::Files,
            "browser" => Self::Browser,
            "agents" => Self::Agents,
            "usage" => Self::Usage,
            "plan" => Self::Plan,
            "leaderboards" => Self::Leaderboards,
            "new-tab" => Self::NewTab,
            _ => Self::Inspector,
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Inspector => "inspector",
            Self::Review => "review",
            Self::Files => "files",
            Self::Browser => "browser",
            Self::Agents => "agents",
            Self::Usage => "usage",
            Self::Plan => "plan",
            Self::Leaderboards => "leaderboards",
            Self::NewTab => "new-tab",
        }
    }

    pub const fn default_group(self) -> DockGroup {
        match self {
            Self::Inspector => DockGroup::Overview,
            Self::Review | Self::Files => DockGroup::Workspace,
            Self::Browser => DockGroup::Browser,
            Self::Agents => DockGroup::Agents,
            Self::Usage => DockGroup::Usage,
            Self::Plan => DockGroup::Plan,
            Self::Leaderboards => DockGroup::Leaderboards,
            Self::NewTab => DockGroup::NewTab,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockGroup {
    Overview,
    Workspace,
    Browser,
    Agents,
    Usage,
    Plan,
    Leaderboards,
    NewTab,
}

/// 单个 Dock 页签描述符。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockTab {
    pub id: String,
    pub kind: DockTabKind,
    pub group: DockGroup,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
}

/// 检查器子标签页。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InspectorTab {
    Overview,
    Changes,
    Diff,
    Plan,
    Browser,
    Sessions,
}

impl InspectorTab {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "changes" => Self::Changes,
            "diff" => Self::Diff,
            "plan" => Self::Plan,
            "browser" => Self::Browser,
            "sessions" => Self::Sessions,
            _ => Self::Overview,
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Changes => "changes",
            Self::Diff => "diff",
            Self::Plan => "plan",
            Self::Browser => "browser",
            Self::Sessions => "sessions",
        }
    }
}

/// 全局拖拽放置浮层提示分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropHintKind {
    File,
    Workspace,
    Text,
}

/// Harness 壳层状态容器（驱动侧栏、右 Dock、底部终端、弹窗与徽标）。
#[derive(Debug, Clone)]
pub struct ShellUiStore {
    pub rail_open: bool,
    pub dock_open: bool,
    pub dock_width: u32,
    pub dock_wide: bool,
    /// 右侧栏拖拽调整宽度期间的瞬态 `(起始鼠标 X, 起始有效宽度)`（仅内存，不落盘）。
    pub dock_resizing: Option<(f32, u32)>,
    pub term_open: bool,
    pub term_height: u32,
    pub semantic: bool,
    pub capsule_open: bool,
    pub inbox_open: bool,
    pub settings_open: bool,
    pub settings_tab: Option<String>,
    pub palette_open: bool,
    pub about_open: bool,
    pub inspector_tab: InspectorTab,
    pub open_tabs: Vec<DockTab>,
    pub active_tab_id: String,
    pub closed_tabs: Vec<DockTab>,
    pub full_view_tab_id: Option<String>,
    pub unread: bool,
    pub drop_hint: Option<DropHintKind>,
    pub auto_rail_collapsed: bool,
    pub auto_dock_collapsed: bool,
}

impl ShellUiStore {
    /// 从持久化配置恢复初始壳层布局状态。
    pub fn from_prefs(prefs: &PreferencesStore) -> Self {
        Self::from_persisted(&prefs.snapshot().shell_ui)
    }

    /// 直接从持久化布局快照结构构造（避免持锁或跨借用）。
    pub fn from_persisted(p: &PersistedShellUi) -> Self {
        let mut open_tabs: Vec<DockTab> = if p.open_kinds.is_empty() {
            vec![
                default_tab(DockTabKind::Inspector),
                default_tab(DockTabKind::Browser),
                default_tab(DockTabKind::Leaderboards),
            ]
        } else {
            p.open_kinds
                .iter()
                .map(|raw| {
                    let kind = match DockTabKind::from_wire(raw) {
                        DockTabKind::Usage => DockTabKind::Inspector,
                        other => other,
                    };
                    default_tab(kind)
                })
                .collect()
        };
        let mut seen = std::collections::HashSet::new();
        open_tabs.retain(|t| t.path.is_some() || seen.insert(t.kind));
        let active_kind = match DockTabKind::from_wire(&p.active_kind) {
            DockTabKind::Usage => DockTabKind::Inspector,
            other => other,
        };
        let active_tab_id = open_tabs
            .iter()
            .find(|t| t.kind == active_kind)
            .or_else(|| open_tabs.first())
            .map(|t| t.id.clone())
            .unwrap_or_else(|| "tab-inspector".to_string());

        Self {
            rail_open: p.rail_open,
            dock_open: p.dock_open,
            dock_width: p.dock_width.clamp(DOCK_WIDTH_MIN, DOCK_WIDTH_MAX),
            dock_wide: p.dock_wide,
            dock_resizing: None,
            term_open: p.term_open,
            term_height: p.term_height.clamp(TERM_HEIGHT_MIN, TERM_HEIGHT_MAX),
            semantic: p.semantic,
            capsule_open: p.capsule_open,
            inbox_open: false,
            settings_open: false,
            settings_tab: None,
            palette_open: false,
            about_open: false,
            inspector_tab: InspectorTab::from_wire(&p.inspector_tab),
            open_tabs,
            active_tab_id,
            closed_tabs: Vec::new(),
            full_view_tab_id: None,
            unread: false,
            drop_hint: None,
            auto_rail_collapsed: false,
            auto_dock_collapsed: false,
        }
    }

    fn persist(&self, prefs: &PreferencesStore) {
        let active_kind = self
            .open_tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .map_or("inspector", |t| t.kind.as_wire())
            .to_string();
        let open_kinds = self
            .open_tabs
            .iter()
            .filter(|t| t.path.is_none())
            .map(|t| t.kind.as_wire().to_string())
            .collect();
        let next = PersistedShellUi {
            rail_open: self.rail_open,
            dock_open: self.dock_open,
            dock_width: self.dock_width,
            dock_wide: self.dock_wide,
            term_open: self.term_open,
            term_height: self.term_height,
            semantic: self.semantic,
            capsule_open: self.capsule_open,
            inspector_tab: self.inspector_tab.as_wire().to_string(),
            active_kind,
            open_kinds,
        };
        prefs.update(|d| {
            d.shell_ui = next;
        });
    }

    /// 打开或聚焦指定 Dock 标签页并展开右侧 Dock（文件类型按 `path` 去重）。
    pub fn open_dock_tab(
        &mut self,
        kind: DockTabKind,
        path: Option<String>,
        title: Option<String>,
        prefs: &PreferencesStore,
        cx: &mut Context<Self>,
    ) {
        // 用量卡片已与检查器合二为一：任何旧的 Usage 标签请求均聚焦检查器概览。
        let kind = if kind == DockTabKind::Usage {
            self.inspector_tab = InspectorTab::Overview;
            DockTabKind::Inspector
        } else {
            kind
        };
        self.full_view_tab_id = None;
        let existing_idx = if kind == DockTabKind::Files {
            self.open_tabs
                .iter()
                .position(|t| t.kind == DockTabKind::Files && t.path == path)
        } else {
            self.open_tabs.iter().position(|t| t.kind == kind)
        };

        if let Some(idx) = existing_idx {
            self.active_tab_id = self.open_tabs[idx].id.clone();
        } else {
            let tab = DockTab {
                id: if kind == DockTabKind::Files {
                    format!("tab-file-{}", uuid::Uuid::new_v4())
                } else {
                    format!("tab-{}", kind.as_wire())
                },
                kind,
                group: kind.default_group(),
                title: title.unwrap_or_default(),
                path,
                meta: None,
            };
            self.active_tab_id = tab.id.clone();
            self.open_tabs.push(tab);
        }
        self.dock_open = true;
        self.persist(prefs);
        cx.notify();
    }

    /// 关闭指定 Dock 标签页（保留最近关闭历史以便恢复；全部关闭时自动收起 Dock）。
    pub fn close_dock_tab(&mut self, id: &str, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        let Some(pos) = self.open_tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let removed = self.open_tabs.remove(pos);
        self.closed_tabs.push(removed);
        if self.closed_tabs.len() > 20 {
            self.closed_tabs.remove(0);
        }
        if self.full_view_tab_id.as_deref() == Some(id) {
            self.full_view_tab_id = None;
        }
        if self.active_tab_id == id {
            self.active_tab_id = self
                .open_tabs
                .get(pos.min(self.open_tabs.len().saturating_sub(1)))
                .map(|t| t.id.clone())
                .unwrap_or_default();
        }
        if self.open_tabs.is_empty() {
            self.dock_open = false;
        }
        self.persist(prefs);
        cx.notify();
    }

    /// 重开最近一次关闭的标签页。
    pub fn reopen_closed_tab(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        let Some(tab) = self.closed_tabs.pop() else {
            return;
        };
        self.active_tab_id = tab.id.clone();
        self.open_tabs.push(tab);
        self.dock_open = true;
        self.persist(prefs);
        cx.notify();
    }

    /// 开始拖拽调整右栏宽度（从当前有效宽度起步，并退出 `dock_wide` 以免跳变）。
    pub fn begin_dock_resize(
        &mut self,
        start_x: f32,
        effective_width: u32,
        cx: &mut Context<Self>,
    ) {
        let clamped = effective_width.clamp(DOCK_WIDTH_MIN, DOCK_WIDTH_MAX);
        self.dock_wide = false;
        self.dock_width = clamped;
        self.dock_resizing = Some((start_x, clamped));
        cx.notify();
    }

    /// 根据指针横向位移实时更新右栏宽度（仅更新内存态，确保跟手 1:1 追踪）。
    pub fn update_dock_resize(&mut self, cur_x: f32, max_width: u32, cx: &mut Context<Self>) {
        let Some((start_x, base_w)) = self.dock_resizing else {
            return;
        };
        let delta = (start_x - cur_x).round() as i32;
        let clamp_max = max_width.clamp(DOCK_WIDTH_MIN, DOCK_WIDTH_MAX) as i32;
        let next = (base_w as i32 + delta).clamp(DOCK_WIDTH_MIN as i32, clamp_max) as u32;
        if next != self.dock_width {
            self.dock_width = next;
            cx.notify();
        }
    }

    /// 结束拖拽并落盘最新宽度。
    pub fn end_dock_resize(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        if self.dock_resizing.take().is_some() {
            self.persist(prefs);
            cx.notify();
        }
    }

    /// 双击分隔线复位或切换右栏默认/加宽宽度。
    pub fn reset_dock_width(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        let default_w = PersistedShellUi::default().dock_width;
        self.dock_resizing = None;
        self.dock_wide = false;
        self.dock_width = default_w.clamp(DOCK_WIDTH_MIN, DOCK_WIDTH_MAX);
        self.persist(prefs);
        cx.notify();
    }

    /// 拖拽改宽期间只写内存态（每帧不碰磁盘）。
    pub fn set_dock_width_transient(&mut self, width: u32, cx: &mut Context<Self>) {
        self.dock_width = width.clamp(DOCK_WIDTH_MIN, DOCK_WIDTH_MAX);
        cx.notify();
    }

    /// 拖拽松手提交最终宽度并落盘。
    pub fn commit_dock_width(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        self.persist(prefs);
        cx.notify();
    }

    pub fn toggle_rail(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        self.rail_open = !self.rail_open;
        self.auto_rail_collapsed = false;
        self.persist(prefs);
        cx.notify();
    }

    pub fn toggle_term(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        self.term_open = !self.term_open;
        self.persist(prefs);
        cx.notify();
    }

    pub fn toggle_wide(&mut self, prefs: &PreferencesStore, cx: &mut Context<Self>) {
        self.dock_wide = !self.dock_wide;
        self.persist(prefs);
        cx.notify();
    }

    pub fn open_settings(&mut self, tab: Option<String>, cx: &mut Context<Self>) {
        self.settings_open = true;
        if tab.is_some() {
            self.settings_tab = tab;
        }
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        cx.notify();
    }

    pub fn toggle_palette(&mut self, open: Option<bool>, cx: &mut Context<Self>) {
        self.palette_open = open.unwrap_or(!self.palette_open);
        cx.notify();
    }

    /// 窗口宽度自适应折起逻辑（窄窗自动收起 Dock/侧栏，拉宽后自动恢复）。
    pub fn apply_responsive_width(&mut self, window_width: f32, cx: &mut Context<Self>) {
        let mut changed = false;
        if window_width < 920.0 && self.dock_open {
            self.dock_open = false;
            self.auto_dock_collapsed = true;
            changed = true;
        } else if window_width >= 960.0 && self.auto_dock_collapsed {
            self.dock_open = true;
            self.auto_dock_collapsed = false;
            changed = true;
        }
        if window_width < 680.0 && self.rail_open {
            self.rail_open = false;
            self.auto_rail_collapsed = true;
            changed = true;
        } else if window_width >= 720.0 && self.auto_rail_collapsed {
            self.rail_open = true;
            self.auto_rail_collapsed = false;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }
}

/// 挂接在 GPUI `App` 上的 `ShellUiStore` 实体句柄。
#[derive(Clone)]
pub struct ShellUiHandle(pub gpui_kit::Entity<ShellUiStore>);

impl Global for ShellUiHandle {}

fn default_tab(kind: DockTabKind) -> DockTab {
    DockTab {
        id: format!("tab-{}", kind.as_wire()),
        kind,
        group: kind.default_group(),
        title: String::new(),
        path: None,
        meta: None,
    }
}
