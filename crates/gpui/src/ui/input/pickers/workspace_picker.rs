//! Composer 顶部工作区选择器行构建（无工作区 / 已有本地与 SSH 远程工作区 / 打开本地文件夹 / 连接 SSH 远程工作区）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{AnyElement, App, Entity, Window};
use zhuye_desktop_host::services;

use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::ssh_workspace_dialog::open_ssh_workspace_dialog;
use crate::ui::harness::tailscale_workspace_dialog::open_tailscale_workspace_dialog;
use crate::ui::input::pickers::ComposerPickersState;
use crate::ui::nav::NavController;
use crate::ui::primitives::tr;
use crate::ui::workspace_tokens::{format_remote_workspace_badge, workspace_group_key};

/// 构建 `ActivePicker::Workspace` 弹出菜单的条目列表（含本地与 SSH 远程工作区入口）。
pub(in crate::ui::input) fn build_workspace_picker_rows<F>(
    ent: &Entity<ComposerPickersState>,
    st: &ComposerPickersState,
    t: &ZhuyeTheme,
    cx: &App,
    picker_row: F,
) -> Vec<AnyElement>
where
    F: Fn(
        String,
        Option<(Icon, bool)>,
        String,
        &ZhuyeTheme,
        Box<dyn Fn(&mut Window, &mut App) + 'static>,
    ) -> AnyElement,
{
    let mut rows = Vec::new();
    let turns_empty = cx
        .try_global::<AgentStoreHandle>()
        .is_none_or(|h| h.0.read(cx).state().turns().is_empty());
    if turns_empty {
        let ent_none = ent.clone();
        rows.push(picker_row(
            "ws-__none__".to_string(),
            None,
            tr("composer.top.noWorkspace", cx),
            t,
            Box::new(move |_, cx| {
                ent_none.update(cx, |s, cx| s.close(cx));
                NavController::clear_workspace_new_chat(cx);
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
        let row_id = format!(
            "ws-{}",
            workspace_group_key(&ws.path, ws.remote_host.as_deref())
        );
        if let Some(rhost) = ws.remote_host.clone() {
            let badge = format_remote_workspace_badge(&rhost);
            let label = format!("{badge} · {} ({})", ws.label, ws.path);
            rows.push(picker_row(
                row_id,
                Some((Icon::new(gpui_kit::assets::IconName::Server), true)),
                label,
                t,
                Box::new(move |_, cx| {
                    ent_c.update(cx, |s, cx| s.close(cx));
                    NavController::open_remote_workspace_new_chat(
                        rhost.clone(),
                        p.clone(),
                        Some(true),
                        cx,
                    );
                }),
            ));
        } else {
            rows.push(picker_row(
                row_id,
                Some((Icon::new(IconName::Folder), false)),
                format!("{} ({})", ws.label, ws.path),
                t,
                Box::new(move |_, cx| {
                    ent_c.update(cx, |s, cx| s.close(cx));
                    NavController::open_workspace_new_chat(p.clone(), Some(true), cx);
                }),
            ));
        }
    }

    let ent_add = ent.clone();
    let pick_prompt = tr("sidebar.openProject", cx);
    rows.push(picker_row(
        "ws-__open_folder__".to_string(),
        Some((Icon::new(IconName::FolderOpen), false)),
        tr("composer.top.openFolder", cx),
        t,
        Box::new(move |_, cx| {
            ent_add.update(cx, |s, cx| s.close(cx));
            let task = pick_directory(pick_prompt.clone(), cx);
            cx.spawn(async move |cx| {
                let Some(picked) = task.await else {
                    return;
                };
                let p2 = picked.display().to_string();
                cx.update(|cx| {
                    NavController::open_workspace_new_chat(p2, Some(true), cx);
                });
            })
            .detach();
        }),
    ));

    if cx
        .try_global::<crate::app::HostRuntime>()
        .is_some_and(|rt| services::connect::is_remote_extension_ready(&rt.agent))
    {
        let ent_ssh = ent.clone();
        rows.push(picker_row(
            "ws-__ssh_remote__".to_string(),
            Some((Icon::new(gpui_kit::assets::IconName::Server), true)),
            tr("workspace.connectSsh", cx),
            t,
            Box::new(move |window, cx| {
                ent_ssh.update(cx, |s, cx| s.close(cx));
                open_ssh_workspace_dialog(window, cx);
            }),
        ));

        let ent_ts = ent.clone();
        rows.push(picker_row(
            "ws-__ts_peer__".to_string(),
            Some((Icon::new(IconName::FolderOpen), true)),
            tr("sidebar.ws.addTailscale", cx),
            t,
            Box::new(move |window, cx| {
                ent_ts.update(cx, |s, cx| s.close(cx));
                open_tailscale_workspace_dialog(None, window, cx);
            }),
        ));
    }

    rows
}
