//! Composer 顶部工作区选择器行构建（无工作区 / 已有本地工作区 / 打开本地文件夹 / 连接 SSH 远程工作区）。

use gpui_kit::{AnyElement, App, Entity, Window};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::ssh_workspace_dialog::open_ssh_workspace_dialog;
use crate::ui::input::pickers::ComposerPickersState;
use crate::ui::nav::NavController;
use crate::ui::primitives::tr;

/// 构建 `ActivePicker::Workspace` 弹出菜单的条目列表（含本地与 SSH 远程工作区入口）。
pub(in crate::ui::input) fn build_workspace_picker_rows<F>(
    ent: &Entity<ComposerPickersState>,
    st: &ComposerPickersState,
    t: &ZhuyeTheme,
    cx: &App,
    picker_row: F,
) -> Vec<AnyElement>
where
    F: Fn(String, String, &ZhuyeTheme, Box<dyn Fn(&mut Window, &mut App) + 'static>) -> AnyElement,
{
    let mut rows = Vec::new();
    let turns_empty = cx
        .try_global::<AgentStoreHandle>()
        .is_none_or(|h| h.0.read(cx).state().turns().is_empty());
    if turns_empty {
        let ent_none = ent.clone();
        rows.push(picker_row(
            "ws-__none__".to_string(),
            tr("composer.top.noWorkspace", cx),
            t,
            Box::new(move |_, cx| {
                let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                    return;
                };
                let e2 = ent_none.clone();
                cx.spawn(async move |cx| {
                    let _ = host
                        .spawn_agent(|agent| async move {
                            services::workspaces::clear_workspace(&agent).await
                        })
                        .await;
                    cx.update(|cx| {
                        e2.update(cx, |s, cx| {
                            s.close(cx);
                            s.refresh_all(cx);
                        });
                        NavController::notify_workspace_changed(cx);
                    });
                })
                .detach();
            }),
        ));
    }

    for ws in st
        .workspaces
        .iter()
        .filter(|ws| !ws.hidden && !services::workspaces::is_placeholder_workspace_path(&ws.path))
    {
        let p = ws.path.clone();
        let ent_c = ent.clone();
        rows.push(picker_row(
            format!("ws-{}", ws.path),
            format!("{} ({})", ws.label, ws.path),
            t,
            Box::new(move |_, cx| {
                let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                    return;
                };
                let p2 = p.clone();
                let e2 = ent_c.clone();
                cx.spawn(async move |cx| {
                    let res = host
                        .spawn_agent(|agent| async move {
                            services::workspaces::set_workspace(&agent, p2, Some(true)).await
                        })
                        .await;
                    cx.update(|cx| {
                        e2.update(cx, |s, cx| {
                            s.close(cx);
                            s.refresh_all(cx);
                        });
                        if let Ok(Ok(())) = res {
                            NavController::refresh_sessions_and_workspaces(cx);
                        }
                    });
                })
                .detach();
            }),
        ));
    }

    let ent_add = ent.clone();
    let pick_prompt = tr("sidebar.openProject", cx);
    rows.push(picker_row(
        "ws-__open_folder__".to_string(),
        tr("composer.top.openFolder", cx),
        t,
        Box::new(move |_, cx| {
            ent_add.update(cx, |s, cx| s.close(cx));
            let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                return;
            };
            let e2 = ent_add.clone();
            let task = pick_directory(pick_prompt.clone(), cx);
            cx.spawn(async move |cx| {
                let Some(picked) = task.await else {
                    return;
                };
                let p2 = picked.display().to_string();
                let res = host
                    .spawn_agent(|agent| async move {
                        services::workspaces::set_workspace(&agent, p2, Some(true)).await
                    })
                    .await;
                cx.update(|cx| {
                    e2.update(cx, |s, cx| s.refresh_all(cx));
                    if let Ok(Ok(())) = res {
                        NavController::refresh_sessions_and_workspaces(cx);
                    }
                });
            })
            .detach();
        }),
    ));

    let ent_ssh = ent.clone();
    rows.push(picker_row(
        "ws-__ssh_remote__".to_string(),
        tr("workspace.connectSsh", cx),
        t,
        Box::new(move |window, cx| {
            ent_ssh.update(cx, |s, cx| s.close(cx));
            open_ssh_workspace_dialog(window, cx);
        }),
    ));

    rows
}
