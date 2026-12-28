//! 侧栏工作区分组操作动作（新建工作区会话、跳转 Worktrees、重命名、删除与选择目录）。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, InteractiveElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::ssh_workspace_dialog::open_ssh_workspace_dialog;
use crate::ui::harness::tailscale_workspace_dialog::open_tailscale_workspace_dialog;
use crate::ui::nav::NavController;
use crate::ui::primitives::{named_debug_selector, tr};
use crate::ui::settings::provider_icons::ui_icon_pencil;

impl SidebarView {
    /// 在指定本地工作区下发起新会话（兼容测试与外部直接传路径调用）。
    pub(crate) fn new_chat_in_workspace(&mut self, ws_path: String, cx: &mut Context<Self>) {
        self.new_chat_in_workspace_entry(ws_path.clone(), ws_path, None, cx);
    }

    /// 在指定本地或 SSH 远程工作区下发起新会话。
    pub(crate) fn new_chat_in_workspace_entry(
        &mut self,
        ws_key: String,
        ws_path: String,
        remote_host: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.menu_workspace_path = None;
        self.hidden_workspaces.remove(&ws_key);
        self.hidden_workspaces.remove(&ws_path);
        if let Some(host) = remote_host {
            NavController::open_remote_workspace_new_chat(host, ws_path, Some(true), cx);
        } else {
            NavController::open_workspace_new_chat(ws_path, Some(true), cx);
        }
    }

    /// 创建一个不属于任何工作区的新会话（同步清窗隔离 + 串行切至无归属态）。
    pub(crate) fn new_unassigned_chat(&mut self, cx: &mut Context<Self>) {
        self.menu_workspace_path = None;
        self.menu_session_key = None;
        NavController::clear_workspace_new_chat(cx);
    }

    /// 切换当前本地或 SSH 远程工作区并打开 Git -> Worktrees 标签页。
    pub(crate) fn open_workspace_worktrees_entry(
        &mut self,
        ws_path: String,
        remote_host: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.menu_workspace_path = None;
        let switch_gen = cx.try_global::<AgentStoreHandle>().cloned().map(|h| {
            let rh = remote_host.clone();
            let wp = rh.as_ref().map(|_| ws_path.clone());
            h.0.update(cx, |s, cx| s.clear_to_home_with_workspace(rh, wp, cx))
        });
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            NavController::open_git_worktrees(cx);
            return;
        };
        let agent = host.agent.clone();
        let is_remote = remote_host.is_some();
        cx.spawn(async move |_, cx| {
            let res = host
                .spawn_transition(async move {
                    if let Some(rh) = remote_host {
                        services::workspaces::set_remote_workspace(&agent, rh, ws_path, Some(true))
                            .await
                    } else {
                        services::workspaces::set_workspace(&agent, ws_path, Some(true)).await
                    }
                })
                .await;
            cx.update(|cx| {
                NavController::finish_workspace_switch_result(switch_gen, res, cx);
                NavController::go_home_with_remote_policy(is_remote, cx);
                NavController::open_git_worktrees(cx);
            });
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

    /// 从侧栏移除指定本地或 SSH 远程工作区项目。
    pub(crate) fn delete_workspace_project_entry(
        &mut self,
        ws_key: String,
        ws_path: String,
        remote_host: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.menu_workspace_path = None;
        self.hidden_workspaces.insert(ws_key.clone());
        self.workspaces
            .retain(|w| !(w.path == ws_path && w.remote_host == remote_host));
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            prefs.remove_workspace_prefs(&ws_key);
        }
        if let Some(host) = cx.try_global::<HostRuntime>() {
            let _ = services::workspaces::remove_workspace_entry(&host.agent, ws_path, remote_host);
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

/// 渲染工作区右侧 `⋯` 下拉菜单（Worktrees / 编辑项目 / 置顶 / 删除项目 / 管理项目 / 连接 SSH 远程工作区）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_workspace_menu(
    weak_sb: &gpui_kit::WeakEntity<SidebarView>,
    ws_key: &str,
    ws_path: &str,
    remote_host: Option<String>,
    ws_label: &str,
    is_pinned: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (w1, w2, w3, w4, w5, w6) = (
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
    );
    let p1 = ws_path.to_string();
    let k2 = ws_key.to_string();
    let k3 = ws_key.to_string();
    let k4 = ws_key.to_string();
    let p4 = ws_path.to_string();
    let h1 = remote_host.clone();
    let h4 = remote_host;
    let lbl = ws_label.to_string();

    div()
        .id("sb-ws-menu")
        .debug_selector(|| "sb-ws-menu".into())
        .w(px(208.0))
        .p(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(ws_menu_item(
            "sb-ws-act-worktrees",
            Icon::new(IconName::Frame),
            tr("git.worktrees", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w1.update(cx, |this, cx| {
                    this.open_workspace_worktrees_entry(p1.clone(), h1.clone(), cx);
                });
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-edit",
            ui_icon_pencil(),
            tr("sidebar.group.editProject", cx),
            false,
            t,
            move |_, window, cx| {
                let _ = w2.update(cx, |this, cx| {
                    this.begin_rename_workspace(k2.clone(), lbl.clone(), window, cx);
                });
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-pin",
            Icon::new(if is_pinned {
                IconName::StarFill
            } else {
                IconName::Star
            }),
            tr(
                if is_pinned {
                    "harness.sb.unpin"
                } else {
                    "harness.sb.pin"
                },
                cx,
            ),
            false,
            t,
            move |_, _, cx| {
                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                    prefs.toggle_pinned_workspace(&k3);
                }
                let _ = w3.update(cx, |this, cx| {
                    this.menu_workspace_path = None;
                    cx.notify();
                });
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-delete",
            Icon::new(IconName::Delete),
            tr("sidebar.group.deleteProject", cx),
            true,
            t,
            move |_, _, cx| {
                let _ = w4.update(cx, |this, cx| {
                    this.delete_workspace_project_entry(k4.clone(), p4.clone(), h4.clone(), cx);
                });
            },
        ))
        .child(div().h(px(1.0)).w_full().my(px(2.0)).bg(t.line))
        .child(ws_menu_item(
            "sb-ws-act-manage",
            Icon::new(IconName::Folder),
            tr("sidebar.group.manageProjects", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w5.update(cx, |this, cx| this.manage_projects_pick(cx));
            },
        ))
        .when(remote_extension_ready(cx), |m| {
            m.child(ws_menu_item(
                "sb-ws-act-ssh",
                Icon::new(gpui_kit::assets::IconName::Server),
                tr("workspace.connectSsh", cx),
                false,
                t,
                move |_, window, cx| {
                    let _ = w6.update(cx, |this, cx| {
                        this.menu_workspace_path = None;
                        cx.notify();
                    });
                    open_ssh_workspace_dialog(window, cx);
                },
            ))
        })
}

/// 渲染侧栏 `+` 添加工作区弹出菜单（本地文件夹 / 连接 SSH 远程工作区）。
pub(crate) fn render_add_workspace_menu(
    weak_sb: &gpui_kit::WeakEntity<SidebarView>,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let w_local = weak_sb.clone();
    let w_ssh = weak_sb.clone();
    let w_ts = weak_sb.clone();
    div()
        .id("sb-ws-add-menu")
        .debug_selector(|| "sb-ws-add-menu".into())
        .w(px(216.0))
        .p(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(ws_menu_item(
            "sb-ws-add-local",
            Icon::new(IconName::Folder),
            tr("workspace.addLocal", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w_local.update(cx, |this, cx| {
                    this.add_ws_menu_open = false;
                    this.manage_projects_pick(cx);
                });
            },
        ))
        .when(remote_extension_ready(cx), |m| {
            m.child(ws_menu_item(
                "sb-ws-add-ssh",
                Icon::new(gpui_kit::assets::IconName::Server),
                tr("workspace.connectSsh", cx),
                false,
                t,
                move |_, window, cx| {
                    let _ = w_ssh.update(cx, |this, cx| {
                        this.add_ws_menu_open = false;
                        cx.notify();
                    });
                    open_ssh_workspace_dialog(window, cx);
                },
            ))
            .child(ws_menu_item(
                "sb-ws-add-ts",
                Icon::new(IconName::FolderOpen),
                tr("sidebar.ws.addTailscale", cx),
                false,
                t,
                move |_, window, cx| {
                    let _ = w_ts.update(cx, |this, cx| {
                        this.add_ws_menu_open = false;
                        cx.notify();
                    });
                    open_tailscale_workspace_dialog(None, window, cx);
                },
            ))
        })
}

fn remote_extension_ready(cx: &App) -> bool {
    cx.try_global::<HostRuntime>()
        .is_some_and(|rt| services::connect::is_remote_extension_ready(&rt.agent))
}

fn ws_menu_item<F>(
    id: &'static str,
    icon: Icon,
    label: String,
    danger: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> gpui_kit::Stateful<gpui_kit::Div>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    let fg = if danger { t.danger } else { t.fg_2 };
    let elem_id: ElementId = id.into();
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(t.fs_xs))
            .text_color(fg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_click)
            .child(icon.size(px(13.0)).text_color(fg))
            .child(label),
        &elem_id,
    )
}

impl SidebarView {
    /// 渲染侧栏共用的「显示更多 / 收起」折叠切换行。
    pub(crate) fn render_fold_toggle_row(
        row_id: ElementId,
        label: String,
        on_click: impl Fn(&mut Self, &gpui_kit::ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let hover = t.fill;
        div().child(named_debug_selector(
            div()
                .id(row_id.clone())
                .px(px(14.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(t.fg_2))
                .on_click(cx.listener(on_click))
                .child(label),
            &row_id,
        ))
    }

    pub(crate) fn render_workspaces_show_more_row(
        &self,
        hidden_count: usize,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let label = if self.workspaces_expanded {
            tr("sidebar.group.showLess", cx).to_string()
        } else {
            format!("{} ({hidden_count})", tr("sidebar.group.showMore", cx))
        };
        Self::render_fold_toggle_row(
            ElementId::from("sb-workspaces-show-more"),
            label,
            |this, _, _, cx| {
                this.workspaces_expanded = !this.workspaces_expanded;
                cx.notify();
            },
            t,
            cx,
        )
    }

    pub(crate) fn render_ws_show_more_row(
        &self,
        ws_path: &str,
        expanded: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let ws_toggle = ws_path.to_string();
        let row_id = ElementId::from(SharedString::from(format!("sb-ws-show-more-{ws_path}")));
        let label = tr(
            if expanded {
                "sidebar.group.showLess"
            } else {
                "sidebar.group.showMore"
            },
            cx,
        )
        .to_string();
        Self::render_fold_toggle_row(
            row_id,
            label,
            move |this, _, _, cx| {
                if !this.expanded_ws_sessions.remove(&ws_toggle) {
                    this.expanded_ws_sessions.insert(ws_toggle.clone());
                }
                cx.notify();
            },
            t,
            cx,
        )
    }
}
