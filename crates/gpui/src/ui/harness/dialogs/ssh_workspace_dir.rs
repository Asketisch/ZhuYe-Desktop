//! SSH 远程工作区建连成功后的交互式远程目录浏览器视图（第二步选定工作区目录）。

use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    App, ElementId, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px,
};

use zhuye_desktop_host::services::connect::RemoteConnectStage;

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::ssh_workspace_state::SshWorkspaceDialogState;
use crate::ui::primitives::{named_debug_selector, pill_btn, tr, tr_vars};

/// 渲染第二步：已连 SSH 主机的远程目录树导航与选定工作区确认卡片。
pub(super) fn render_dir_browser_step(
    state: &Entity<SshWorkspaceDialogState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::AnyElement {
    let snap = state.read(cx);
    let host_label = snap
        .active_host
        .as_ref()
        .map(|h| match &h.user {
            Some(u) if !u.is_empty() => format!("{} ({u}@{}:{})", h.name, h.host, h.port),
            _ => format!("{} ({}:{})", h.name, h.host, h.port),
        })
        .unwrap_or_default();
    let listing = snap.browse_listing.clone();
    let selected_dir = snap.selected_dir.clone();
    let in_browse_path = snap.in_browse_path.clone();
    let error = snap.error.clone();
    let busy = snap.connecting;
    let stage = snap.connect_stage.clone();
    let cli_notice = match stage.as_ref() {
        Some(RemoteConnectStage::InstallingCli { relay: false }) if busy => {
            Some((tr("sshWorkspace.stageInstalling", cx), false))
        }
        Some(RemoteConnectStage::InstallingCli { relay: true }) if busy => {
            Some((tr("sshWorkspace.stageInstallingRelay", cx), false))
        }
        _ => listing.as_ref().and_then(|l| {
            if l.zhuye_installed == Some(false) {
                let text = match l.remote_platform.as_ref() {
                    Some(plat) => {
                        tr_vars("sshWorkspace.zhuyeMissingHint", &[("platform", plat)], cx)
                    }
                    None => tr("sshWorkspace.zhuyeMissingHintGeneric", cx),
                };
                Some((text, true))
            } else if l.needs_cli_upgrade {
                let found = l.zhuye_version.as_deref().unwrap_or("unknown");
                Some((
                    tr_vars(
                        "remote.ssh.versionMismatch",
                        &[("found", found), ("expected", &l.submodule_version)],
                        cx,
                    ),
                    true,
                ))
            } else {
                None
            }
        }),
    };

    let st_back = state.clone();
    let st_go = state.clone();
    let st_up = state.clone();
    let has_parent = listing
        .as_ref()
        .and_then(|l| l.parent_dir.as_ref())
        .is_some();

    let cur_dir_str = listing
        .as_ref()
        .map(|l| l.current_dir.clone())
        .unwrap_or_else(|| selected_dir.clone());
    let st_sel_cur = state.clone();
    let cur_dir_for_sel = cur_dir_str.clone();
    let cur_selected = selected_dir == cur_dir_str && !cur_dir_str.is_empty();

    div()
        .id("ssh-ws-dlg-root")
        .debug_selector(|| "ssh-ws-dlg-root".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .id("ssh-ws-dir-browser")
                .debug_selector(|| "ssh-ws-dir-browser".into())
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(RADIUS_SM))
                .bg(t.ok_bg)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Icon::new(IconName::Check).size(px(13.0)).text_color(t.ok))
                        .child(div().text_size(px(t.fs_xs)).text_color(t.ok).child(tr_vars(
                            "sshWorkspace.dirStepHeader",
                            &[("host", host_label)],
                            cx,
                        ))),
                )
                .child(
                    pill_btn(
                        "ssh-ws-back-host",
                        tr("sshWorkspace.backToHosts", cx),
                        false,
                        t,
                    )
                    .when(busy, |el| el.opacity(0.45))
                    .when(!busy, |el| {
                        el.on_click(move |_, _, cx| {
                            st_back.update(cx, |s, cx| s.back_to_host_step(cx));
                        })
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(named_debug_selector(
                    div()
                        .id("ssh-ws-browse-path")
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&in_browse_path).small()),
                    &ElementId::from("ssh-ws-browse-path"),
                ))
                .child(
                    pill_btn("ssh-ws-dir-go", tr("sshWorkspace.browseGo", cx), false, t)
                        .when(busy, |el| el.opacity(0.45))
                        .when(!busy, |el| {
                            el.on_click(move |_, _, cx| {
                                st_go.update(cx, |s, cx| s.browse_from_input(cx));
                            })
                        }),
                )
                .child(
                    pill_btn("ssh-ws-dir-up", tr("sshWorkspace.browseUp", cx), false, t)
                        .when(busy || !has_parent, |el| el.opacity(0.45))
                        .when(!busy && has_parent, |el| {
                            el.on_click(move |_, _, cx| {
                                st_up.update(cx, |s, cx| s.browse_parent(cx));
                            })
                        }),
                ),
        )
        .child(
            div()
                .id("ssh-ws-dir-list")
                .debug_selector(|| "ssh-ws-dir-list".into())
                .w_full()
                .max_h(px(210.0))
                .overflow_y_scroll()
                .rounded(px(RADIUS_SM))
                .bg(t.bg_2)
                .border_1()
                .border_color(t.line)
                .p(px(6.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(named_debug_selector(
                    div()
                        .id("ssh-ws-dir-current")
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .border_1()
                        .border_color(if cur_selected { t.accent } else { t.line })
                        .bg(if cur_selected { t.accent_bg } else { t.surface })
                        .cursor_pointer()
                        .hover(|s| s.bg(t.fill))
                        .on_click(move |_, _, cx| {
                            let p = cur_dir_for_sel.clone();
                            st_sel_cur.update(cx, |s, cx| s.select_dir(&p, cx));
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(13.0))
                                        .text_color(if cur_selected { t.accent } else { t.fg_3 }),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(t.fg)
                                        .child(format!(
                                            "{} ({})",
                                            tr("sshWorkspace.currentDir", cx),
                                            cur_dir_str
                                        )),
                                ),
                        ),
                    &ElementId::from("ssh-ws-dir-current"),
                ))
                .when_some(listing.as_ref(), |col, list| {
                    if list.dirs.is_empty() {
                        return col.child(
                            div()
                                .px(px(8.0))
                                .py(px(10.0))
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .child(tr("sshWorkspace.noSubdirs", cx)),
                        );
                    }
                    col.children(list.dirs.iter().enumerate().map(|(idx, dir)| {
                        let is_sel = selected_dir == dir.path;
                        let row_id =
                            ElementId::from(SharedString::from(format!("ssh-ws-dir-{idx}")));
                        let enter_id = SharedString::from(format!("ssh-ws-dir-enter-{idx}"));
                        let p_click = dir.path.clone();
                        let p_enter = dir.path.clone();
                        let st_click = state.clone();
                        let st_enter = state.clone();
                        let name = dir.name.clone();

                        named_debug_selector(
                            div()
                                .id(row_id.clone())
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .border_1()
                                .border_color(if is_sel { t.accent } else { t.line })
                                .bg(if is_sel { t.accent_bg } else { t.surface })
                                .cursor_pointer()
                                .hover(|s| s.bg(t.fill))
                                .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
                                    let p = p_click.clone();
                                    let enter = ev.click_count >= 2;
                                    st_click.update(cx, move |s, cx| {
                                        if enter {
                                            s.browse_path(Some(p), cx);
                                        } else {
                                            s.select_dir(&p, cx);
                                        }
                                    });
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            Icon::new(IconName::Folder)
                                                .size(px(13.0))
                                                .text_color(if is_sel { t.accent } else { t.fg_3 }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(t.fs_sm))
                                                .text_color(t.fg)
                                                .child(name),
                                        ),
                                )
                                .child(
                                    pill_btn(enter_id, tr("sshWorkspace.enterDir", cx), false, t)
                                        .when(busy, |el| el.opacity(0.45))
                                        .when(!busy, |el| {
                                            el.on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let p = p_enter.clone();
                                                st_enter
                                                    .update(cx, |s, cx| s.browse_path(Some(p), cx));
                                            })
                                        }),
                                ),
                            &row_id,
                        )
                    }))
                })
                .when(busy && listing.is_none(), |col| {
                    col.child(
                        div()
                            .px(px(8.0))
                            .py(px(10.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("sshWorkspace.loadingDirs", cx)),
                    )
                }),
        )
        .child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(tr_vars(
                    "sshWorkspace.selectedWorkspace",
                    &[("path", selected_dir)],
                    cx,
                )),
        )
        .when_some(cli_notice, |col, (hint, is_warn)| {
            let notice_id = ElementId::from("ssh-ws-cli-notice");
            let (bg, border, fg) = if is_warn {
                (t.warn_bg, t.warn, t.warn)
            } else {
                (t.accent_soft, t.accent, t.accent)
            };
            col.child(named_debug_selector(
                div()
                    .id(notice_id.clone())
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .text_size(px(t.fs_xs))
                    .text_color(fg)
                    .child(hint),
                &notice_id,
            ))
        })
        .when_some(error, |col, msg| {
            let err_id = ElementId::from("ssh-ws-error");
            col.child(named_debug_selector(
                div()
                    .id(err_id.clone())
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.danger_bg)
                    .border_1()
                    .border_color(t.danger)
                    .text_size(px(t.fs_xs))
                    .text_color(t.danger)
                    .child(msg),
                &err_id,
            ))
        })
        .into_any_element()
}
