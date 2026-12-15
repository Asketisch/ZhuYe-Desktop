//! 应用内路由与活动会话导航状态控制器（Wave 1 核心骨架 + Wave 2/3 路由枚举）。

use gpui_kit::{App, AppContext as _, Entity, Global};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, ShellUiHandle};

#[path = "nav_shell_actions.rs"]
mod shell_actions;
pub use shell_actions::ShellActions;
pub(crate) use shell_actions::{render_secondary_route_stub_panel, toast_sig};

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
    /// 模型与提示词配置版本号（切模型/保存模型组时递增，与 `workspace_rev` 隔离以避免误扫磁盘文件树）。
    pub model_config_rev: u64,
    /// 从侧栏/Dock 点击工作区文件时递交给 `FilesPageView` 在右侧主工作区打开的相对路径。
    pub pending_file_open: Option<String>,
    /// 从侧栏工作区菜单触发直达 Git Worktrees 标签页。
    pub pending_git_worktrees: bool,
    /// 从扩展中心 UIHints 等入口跳转 Chat 并预填斜杠命令。
    pub pending_composer_prefill: Option<String>,
    /// 导入会话后待由侧栏展开揭示的工作区列表。
    pending_import_reveal_workspaces: Vec<String>,
    /// 导入会话后待由侧栏展开揭示的会话 ID 列表。
    pending_import_reveal_sessions: Vec<String>,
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

    /// 只读查询当前导航选中的主会话 ID（避免切会话重绑过渡期误落回首页草稿键）。
    pub fn try_active_session_id(cx: &App) -> Option<String> {
        cx.try_global::<NavHandle>()
            .and_then(|h| h.0.read(cx).active_session_id.clone())
    }

    /// 回到首页英雄态（同步清除远程前台绑定并刷新工作区状态，使文件树与 Git 面板安全回到本机）。
    pub fn go_home(cx: &mut App) {
        let had_remote = cx
            .try_global::<crate::app::HostRuntime>()
            .is_some_and(|rt| {
                let was = rt.agent.is_foreground_remote();
                if was {
                    zhuye_desktop_host::services::connect::clear_foreground_remote(&rt.agent);
                }
                was
            });
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.route = NavRoute::Home;
            s.active_session_id = None;
            s.active_sub_session = None;
            s.view_mode = ChatViewMode::Chat;
            if had_remote {
                s.workspace_rev = s.workspace_rev.wrapping_add(1);
            }
            cx.notify();
        });
    }

    /// 新建空白会话并回到首页：同步清空前端窗口并将后端当前会话无损降级至后台占位态。
    pub fn start_new_chat(cx: &mut App) {
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| s.clear_to_home(cx));
        }
        Self::go_home(cx);
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let agent = host.agent.clone();
            drop(host.spawn_transition(async move {
                let _ = services::sessions::unbind_foreground(&agent).await;
            }));
        }
    }

    /// 切换或打开工作区目录并开启干净的新会话：立即清窗隔离旧会话，再串行在后端切目录与降级原会话。
    pub fn open_workspace_new_chat(ws_path: String, unhide: Option<bool>, cx: &mut App) {
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| s.clear_to_home(cx));
        }
        Self::go_home(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::refresh_sessions_and_workspaces(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let res = host
                .spawn_transition(async move {
                    services::workspaces::set_workspace(&agent, ws_path, unhide).await
                })
                .await;
            cx.update(|cx| match res {
                Ok(Ok(())) => {
                    Self::refresh_sessions_and_workspaces(cx);
                }
                Ok(Err(err)) => {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| s.push_toast(ToastKind::Error, err.msg, cx));
                    }
                }
                Err(err) => {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            s.push_toast(ToastKind::Error, err.to_string(), cx);
                        });
                    }
                }
            });
        })
        .detach();
    }

    /// 清除工作区绑定并进入无归属新会话：同步清窗隔离，再串行在后端切无归属态与降级原会话。
    pub fn clear_workspace_new_chat(cx: &mut App) {
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            h.0.update(cx, |s, cx| s.clear_to_home(cx));
        }
        Self::go_home(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            Self::notify_workspace_changed(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |cx| {
            let _ = host
                .spawn_transition(
                    async move { services::workspaces::clear_workspace(&agent).await },
                )
                .await;
            cx.update(|cx| {
                Self::refresh_sessions_and_workspaces(cx);
            });
        })
        .detach();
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

    /// 广播模型/提示词配置变更信号（通知 Composer 选择器与模型总览页同步刷新，不触发工作区目录扫描）。
    pub fn notify_model_config_changed(cx: &mut App) {
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.model_config_rev = s.model_config_rev.saturating_add(1);
            cx.notify();
        });
    }

    /// 登记新近导入的工作区与会话 ID，供侧栏下一次刷新完成后取消隐藏并展开展示。
    pub fn queue_import_reveal(workspaces: Vec<String>, sessions: Vec<String>, cx: &mut App) {
        if workspaces.is_empty() && sessions.is_empty() {
            return;
        }
        let entity = Self::entity(cx);
        entity.update(cx, |s, _| {
            for ws in workspaces {
                if !s.pending_import_reveal_workspaces.contains(&ws) {
                    s.pending_import_reveal_workspaces.push(ws);
                }
            }
            for sid in sessions {
                if !s.pending_import_reveal_sessions.contains(&sid) {
                    s.pending_import_reveal_sessions.push(sid);
                }
            }
        });
    }

    /// 取出并清空等待侧栏显露的导入工作区与会话队列。
    pub fn take_import_reveal(cx: &mut App) -> (Vec<String>, Vec<String>) {
        let entity = Self::entity(cx);
        let has_any = {
            let st = entity.read(cx);
            !st.pending_import_reveal_workspaces.is_empty()
                || !st.pending_import_reveal_sessions.is_empty()
        };
        if !has_any {
            return (Vec::new(), Vec::new());
        }
        entity.update(cx, |s, _| {
            (
                std::mem::take(&mut s.pending_import_reveal_workspaces),
                std::mem::take(&mut s.pending_import_reveal_sessions),
            )
        })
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

    /// 跳转到 Chat 主界面并预填指定文本/斜杠命令（同时收起设置浮层）。
    pub fn open_chat_with_prefill(text: impl Into<String>, cx: &mut App) {
        let cmd = text.into();
        let entity = Self::entity(cx);
        entity.update(cx, |s, cx| {
            s.pending_composer_prefill = Some(cmd);
            s.route = NavRoute::Chat;
            cx.notify();
        });
        if let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() {
            handle.0.update(cx, |s, cx| s.close_settings(cx));
        }
    }

    /// 消费挂起的聊天输入框预填命令。
    pub fn take_pending_composer_prefill(cx: &mut App) -> Option<String> {
        let entity = Self::entity(cx);
        entity.read(cx).pending_composer_prefill.as_ref()?;
        let mut out = None;
        entity.update(cx, |s, _| {
            out = s.pending_composer_prefill.take();
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[gpui_kit::test]
    fn model_config_signal_is_isolated_from_workspace_rev_and_import_reveal_dedups(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nav = NavController::entity(cx);
            let before = nav.read(cx).clone();
            NavController::notify_model_config_changed(cx);
            let after = nav.read(cx).clone();
            assert_eq!(after.workspace_rev, before.workspace_rev);
            assert_eq!(after.model_config_rev, before.model_config_rev + 1);

            NavController::queue_import_reveal(
                vec!["/tmp/a".into(), "/tmp/a".into()],
                vec!["s-1".into()],
                cx,
            );
            let (ws, sids) = NavController::take_import_reveal(cx);
            assert_eq!(ws, vec!["/tmp/a".to_string()]);
            assert_eq!(sids, vec!["s-1".to_string()]);
            let (ws2, sids2) = NavController::take_import_reveal(cx);
            assert!(ws2.is_empty() && sids2.is_empty());
        });
    }
}
