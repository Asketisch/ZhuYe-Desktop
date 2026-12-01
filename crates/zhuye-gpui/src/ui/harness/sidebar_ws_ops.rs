//! 侧栏工作区分组操作动作（新建工作区会话、跳转 Worktrees、重命名、删除与选择目录）。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::nav::NavController;
use crate::ui::primitives::tr;

impl SidebarView {
    /// 在指定工作区下发起新会话（切换工作区 + 回到首页准备输入）。
    pub(crate) fn new_chat_in_workspace(&mut self, ws_path: String, cx: &mut Context<Self>) {
        self.menu_workspace_path = None;
        self.hidden_workspaces.remove(&ws_path);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        let ws = ws_path.clone();
        cx.spawn(async move |weak, cx| {
            let res =
                host.tokio
                    .spawn(async move {
                        services::workspaces::set_workspace(&agent, ws, Some(true)).await
                    })
                    .await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(msg) = res
                    .map_err(|err| format!("{err}"))
                    .and_then(|inner| inner.map_err(|err| err.msg))
                {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            crate::stores::reducer::push_toast(&mut s.state, ToastKind::Error, msg);
                            cx.notify();
                        });
                    }
                    return;
                }
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| s.clear_to_home(cx));
                }
                NavController::go_home(cx);
                NavController::notify_workspace_changed(cx);
                NavController::trigger_session_refresh(cx);
                this.refresh_sessions(cx);
            });
        })
        .detach();
    }

    /// 切换当前工作区并打开 Git -> Worktrees 标签页。
    pub(crate) fn open_workspace_worktrees(&mut self, ws_path: String, cx: &mut Context<Self>) {
        self.menu_workspace_path = None;
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            NavController::open_git_worktrees(cx);
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |_, cx| {
            let _ = host
                .tokio
                .spawn(async move {
                    services::workspaces::set_workspace(&agent, ws_path, Some(true)).await
                })
                .await;
            cx.update(NavController::open_git_worktrees);
        })
        .detach();
    }

    /// 进入工作区名称行内编辑态（Esc / 失焦保持，回车提交）。
    pub(crate) fn begin_rename_workspace(
        &mut self,
        ws_path: String,
        current_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_workspace_path = None;
        self.rename_workspace_path = Some(ws_path.clone());
        let ph = tr("sidebar.group.editProject", cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current_label)
                .placeholder(ph)
        });
        input.update(cx, |st, cx| st.focus(window, cx));
        cx.subscribe(&input, move |this, ent, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let next_name = ent.read(cx).value().to_string();
                this.commit_rename_workspace(ws_path.clone(), next_name, cx);
            }
        })
        .detach();
        self.rename_workspace_input = Some(input);
        cx.notify();
    }

    /// 保存工作区自定义显示名称（为空时清除别名并恢复默认目录名）。
    pub(crate) fn commit_rename_workspace(
        &mut self,
        ws_path: String,
        alias: String,
        cx: &mut Context<Self>,
    ) {
        self.rename_workspace_path = None;
        self.rename_workspace_input = None;
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.set_workspace_alias(&ws_path, &alias);
        }
        cx.notify();
    }

    /// 从侧栏移除工作区项目（保留磁盘代码与历史记录）。
    pub(crate) fn delete_workspace_project(&mut self, ws_path: String, cx: &mut Context<Self>) {
        self.menu_workspace_path = None;
        self.hidden_workspaces.insert(ws_path.clone());
        self.workspaces.retain(|w| w.path != ws_path);
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.remove_workspace_prefs(&ws_path);
        }
        // 单元测试下避免改写用户真实的 `~/.zhuye/workspaces.json`。
        #[cfg(not(test))]
        {
            let _ = services::workspaces::remove_workspace(ws_path);
        }
        cx.notify();
    }

    /// 弹出系统目录选择器以添加或管理现有项目目录。
    pub(crate) fn manage_projects_pick(&mut self, cx: &mut Context<Self>) {
        self.menu_workspace_path = None;
        let prompt = tr("sidebar.openProject", cx);
        let task = pick_directory(prompt, cx);
        cx.spawn(async move |weak, cx| {
            if let Some(picked) = task.await {
                let path = picked.display().to_string();
                let _ = weak.update(cx, |this, cx| {
                    this.new_chat_in_workspace(path, cx);
                });
            }
        })
        .detach();
    }
}
