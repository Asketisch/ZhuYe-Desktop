//! 应用内路由与活动会话导航状态控制器（Wave 1 核心骨架 + Wave 2/3 路由枚举）。

use gpui_kit::{App, AppContext as _, Entity, Global};

use crate::stores::{DockTabKind, InspectorTab, PreferencesStore, ShellUiHandle, ShellUiStore};

/// 聊天主区视图切换环模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatViewMode {
    #[default]
    Chat,
    Trajectory,
}

/// 桌面应用内路由标识（对应原 TanStack Router 路由族）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavRoute {
    #[default]
    Home,
    Chat,
    Automation,
    Marketplace,
    Files,
    Git,
    Memory,
    Models,
    Prompts,
    Mcp,
    Hooks,
    Permissions,
    Remote,
    Goals,
    Trace,
    Usage,
    Sandbox,
    Settings,
}

impl NavRoute {
    /// 用于命令面板或标题面包屑的路线字符串键值。
    pub const fn path(self) -> &'static str {
        match self {
            Self::Home => "/home",
            Self::Chat => "/chat",
            Self::Automation => "/automation",
            Self::Marketplace => "/marketplace",
            Self::Files => "/files",
            Self::Git => "/git",
            Self::Memory => "/memory",
            Self::Models => "/models",
            Self::Prompts => "/prompts",
            Self::Mcp => "/mcp",
            Self::Hooks => "/hooks",
            Self::Permissions => "/permissions",
            Self::Remote => "/remote",
            Self::Goals => "/goals",
            Self::Trace => "/trace",
            Self::Usage => "/usage",
            Self::Sandbox => "/sandbox",
            Self::Settings => "/settings",
        }
    }
}

/// 全局导航状态实体数据。
#[derive(Debug, Clone, Default)]
pub struct NavState {
    pub route: NavRoute,
    pub active_session_id: Option<String>,
    /// 若选中了侧栏子代理子会话，则记录 `(parent_session_id, child_session_id)` 进入只读查看模式。
    pub active_sub_session: Option<(String, String)>,
    pub view_mode: ChatViewMode,
    /// 右上角快捷启动 / 会话筛选等一次性提示触发计数。
    pub session_reload_seq: u64,
    /// 工作区切换版本号（`new_chat_in_workspace` / 工作区选择器变更时递增，通知首页与选择条刷新）。
    pub workspace_rev: u64,
    /// 从侧栏/Dock 点击工作区文件时递交给 `FilesPageView` 在右侧主工作区打开的相对路径。
    pub pending_file_open: Option<String>,
    /// 从侧栏工作区菜单触发直达 Git Worktrees 标签页。
    pub pending_git_worktrees: bool,
}

impl NavState {
    pub fn ensure_global(cx: &mut App) -> Entity<Self> {
        if let Some(handle) = cx.try_global::<NavHandle>() {
            return handle.0.clone();
        }
        let entity = cx.new(|_| Self::default());
        cx.set_global(NavHandle(entity.clone()));
        entity
    }
}

/// GPUI 全局导航句柄。
#[derive(Clone)]
pub struct NavHandle(pub Entity<NavState>);
impl Global for NavHandle {}

/// 导航操作便捷静态辅助入口。
pub struct NavController;

impl NavController {
    /// 取得（必要时懒挂载）导航实体。
    pub fn entity(cx: &mut App) -> Entity<NavState> {
        NavState::ensure_global(cx)
    }

    /// 回到首页英雄态（保留后端连接，不强制清除正在运行的会话，除非调用 `new_chat`）。
    pub fn go_home(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = NavRoute::Home;
            s.active_session_id = None;
            s.active_sub_session = None;
            s.view_mode = ChatViewMode::Chat;
            cx.notify();
        });
    }

    /// 打开或切换到指定主会话（自动退出只读子会话预览）。
    pub fn open_session(session_id: impl Into<String>, cx: &mut App) {
        let sid = session_id.into();
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = NavRoute::Chat;
            s.active_session_id = Some(sid);
            s.active_sub_session = None;
            s.view_mode = ChatViewMode::Chat;
            cx.notify();
        });
    }

    /// 以只读子会话查看模式打开侧栏挂载的 child session，不重绑主线程。
    pub fn open_sub_session(
        parent_id: impl Into<String>,
        child_id: impl Into<String>,
        cx: &mut App,
    ) {
        let pid = parent_id.into();
        let cid = child_id.into();
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = NavRoute::Chat;
            s.active_session_id = Some(pid.clone());
            s.active_sub_session = Some((pid, cid));
            s.view_mode = ChatViewMode::Chat;
            cx.notify();
        });
    }

    /// 退出子会话只读查看并返回父会话。
    pub fn close_sub_session(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.active_sub_session = None;
            cx.notify();
        });
    }

    /// 切换主区路线。
    pub fn navigate(route: NavRoute, cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = route;
            cx.notify();
        });
    }

    /// 返回当前对话（若有活跃会话则进 `/chat`，否则回首页英雄态）。
    pub fn go_chat(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = if s.active_session_id.is_some() {
                NavRoute::Chat
            } else {
                NavRoute::Home
            };
            cx.notify();
        });
        if let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() {
            handle.0.update(cx, |s, cx| s.close_settings(cx));
        }
    }

    /// 打开设置页面并直接定位到指定分区标签。
    pub fn open_settings_tab(tab: &str, cx: &mut App) {
        if let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() {
            let tab_owned = tab.to_string();
            handle
                .0
                .update(cx, |s, cx| s.open_settings(Some(tab_owned), cx));
        }
        Self::navigate(NavRoute::Settings, cx);
    }

    /// 切换对话 / 轨迹视图环。
    pub fn set_view_mode(mode: ChatViewMode, cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.view_mode = mode;
            cx.notify();
        });
    }

    /// 广播列表刷新信号（创建/归档/删除/重命名后触发侧栏重扫）。
    pub fn trigger_session_refresh(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.session_reload_seq = s.session_reload_seq.saturating_add(1);
            cx.notify();
        });
    }

    /// 广播工作区变更信号（通知首页 Hero、标题栏与输入区选择器重拉工作区上下文）。
    pub fn notify_workspace_changed(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.workspace_rev = s.workspace_rev.saturating_add(1);
            cx.notify();
        });
    }

    /// 原子广播会话列表与工作区列表刷新信号（外部会话导入完成后同步驱动侧栏、首页与选择器刷新）。
    pub fn refresh_sessions_and_workspaces(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.session_reload_seq = s.session_reload_seq.saturating_add(1);
            s.workspace_rev = s.workspace_rev.saturating_add(1);
            cx.notify();
        });
    }

    /// 在左侧栏右侧的主工作区中打开指定相对路径文件（类似 VS Code 编辑区，而非底部预览）。
    pub fn open_workspace_file(rel_path: impl Into<String>, cx: &mut App) {
        let path = rel_path.into();
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.pending_file_open = Some(path);
            s.route = NavRoute::Files;
            cx.notify();
        });
        if let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() {
            handle.0.update(cx, |s, cx| s.close_settings(cx));
        }
    }

    /// 消费挂起的工作区文件打开请求。
    pub fn take_pending_file(cx: &mut App) -> Option<String> {
        let entity = Self::entity(cx);
        let has = entity.read(cx).pending_file_open.is_some();
        if !has {
            return None;
        }
        let mut out = None;
        entity.update(cx, |s, _| {
            out = s.pending_file_open.take();
        });
        out
    }

    /// 跳转到 Git 页并定位到 Worktrees 标签页。
    pub fn open_git_worktrees(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.pending_git_worktrees = true;
            s.route = NavRoute::Git;
            cx.notify();
        });
        if let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() {
            handle.0.update(cx, |s, cx| s.close_settings(cx));
        }
    }

    /// 消费挂起的 Git Worktrees 页签定位请求。
    pub fn take_pending_git_worktrees(cx: &mut App) -> bool {
        let entity = Self::entity(cx);
        if !entity.read(cx).pending_git_worktrees {
            return false;
        }
        entity.update(cx, |s, _| {
            s.pending_git_worktrees = false;
        });
        true
    }
}

/// 全局工作台壳层状态更新辅助函数（自动传入并同步 `PreferencesStore`）。
pub struct ShellActions;

impl ShellActions {
    pub fn update_with_prefs(
        cx: &mut App,
        f: impl FnOnce(
            &mut ShellUiStore,
            Option<&PreferencesStore>,
            &mut gpui_kit::Context<ShellUiStore>,
        ),
    ) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let prefs = cx.try_global::<PreferencesStore>().cloned();
        handle.0.update(cx, |s, cx| {
            f(s, prefs.as_ref(), cx);
        });
    }

    pub fn toggle_rail(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_rail(p, cx);
            } else {
                s.rail_open = !s.rail_open;
                cx.notify();
            }
        });
    }

    pub fn toggle_dock(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            let next_open = !s.dock_open;
            if next_open && s.open_tabs.is_empty() {
                if let Some(p) = prefs {
                    s.open_dock_tab(DockTabKind::Inspector, None, None, p, cx);
                } else {
                    let fallback = PreferencesStore::load_from(None);
                    s.open_dock_tab(DockTabKind::Inspector, None, None, &fallback, cx);
                }
                return;
            }
            s.dock_open = next_open;
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.dock_open = s.dock_open);
            }
            cx.notify();
        });
    }

    pub fn toggle_term(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_term(p, cx);
            } else {
                s.term_open = !s.term_open;
                cx.notify();
            }
        });
    }

    pub fn toggle_wide(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_wide(p, cx);
            } else {
                s.dock_wide = !s.dock_wide;
                cx.notify();
            }
        });
    }

    pub fn toggle_semantic(cx: &mut App) -> bool {
        let mut next = true;
        Self::update_with_prefs(cx, |s, prefs, cx| {
            s.semantic = !s.semantic;
            next = s.semantic;
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.semantic = s.semantic);
            }
            cx.notify();
        });
        next
    }

    pub fn toggle_inbox(cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        handle.0.update(cx, |s, cx| {
            s.inbox_open = !s.inbox_open;
            if s.inbox_open {
                s.unread = false;
            }
            cx.notify();
        });
    }

    pub fn toggle_palette(open: Option<bool>, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        handle.0.update(cx, |s, cx| s.toggle_palette(open, cx));
    }

    pub fn open_settings(tab: Option<&str>, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let tab_owned = tab.map(str::to_string);
        handle.0.update(cx, |s, cx| s.open_settings(tab_owned, cx));
    }

    pub fn open_dock_tab(kind: DockTabKind, cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.open_dock_tab(kind, None, None, p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.open_dock_tab(kind, None, None, &fallback, cx);
            }
        });
    }

    pub fn close_dock_tab(id: &str, cx: &mut App) {
        let tab_id = id.to_string();
        Self::update_with_prefs(cx, move |s, prefs, cx| {
            if let Some(p) = prefs {
                s.close_dock_tab(&tab_id, p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.close_dock_tab(&tab_id, &fallback, cx);
            }
        });
    }

    pub fn activate_dock_tab(id: &str, cx: &mut App) {
        let tab_id = id.to_string();
        Self::update_with_prefs(cx, move |s, prefs, cx| {
            if s.open_tabs.iter().any(|t| t.id == tab_id) {
                s.active_tab_id = tab_id;
                s.dock_open = true;
                if let Some(p) = prefs {
                    let active_kind = s
                        .open_tabs
                        .iter()
                        .find(|t| t.id == s.active_tab_id)
                        .map(|t| t.kind.as_wire().to_string());
                    p.update(|d| {
                        d.shell_ui.dock_open = true;
                        if let Some(k) = active_kind {
                            d.shell_ui.active_kind = k;
                        }
                    });
                }
                cx.notify();
            }
        });
    }

    pub fn reopen_closed_tab(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.reopen_closed_tab(p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.reopen_closed_tab(&fallback, cx);
            }
        });
    }

    pub fn set_inspector_tab(tab: InspectorTab, cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            s.inspector_tab = tab;
            if let Some(p) = prefs {
                let wire = match tab {
                    InspectorTab::Overview => "overview",
                    InspectorTab::Changes => "changes",
                    InspectorTab::Plan => "plan",
                    InspectorTab::Browser => "browser",
                    InspectorTab::Sessions => "sessions",
                    InspectorTab::Diff => "diff",
                };
                p.update(|d| d.shell_ui.inspector_tab = wire.to_string());
            }
            cx.notify();
        });
    }

    pub fn toggle_full_view(tab_id: &str, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let target = tab_id.to_string();
        handle.0.update(cx, |s, cx| {
            if s.full_view_tab_id.as_deref() == Some(target.as_str()) {
                s.full_view_tab_id = None;
            } else {
                s.full_view_tab_id = Some(target);
            }
            cx.notify();
        });
    }
}
