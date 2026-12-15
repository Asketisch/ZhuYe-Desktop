//! SSH 远程工作区建连原生 Dialog 视图（供侧栏 `+`、工作区菜单与 Composer 工作区选择器统一唤起）。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use zhuye_desktop_host::services::connect::RemoteConnectStage;

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::connect::known_hosts_dialog::{KnownHostsPrompt, render_known_hosts_card};
use crate::ui::harness::ssh_workspace_dir::render_dir_browser_step;
use crate::ui::harness::ssh_workspace_state::{SshDialogStep, SshWorkspaceDialogState};
use crate::ui::nav::NavController;
use crate::ui::primitives::{named_debug_selector, pill_btn, theme, tr};

/// 打开 SSH 远程工作区建连原生 Dialog（支持选择已保存主机或快捷新增，并在完成后进入远程会话）。
pub(crate) fn open_ssh_workspace_dialog(
    window: &mut Window,
    cx: &mut App,
) -> Entity<SshWorkspaceDialogState> {
    let return_focus = window.focused(cx);
    let win_handle = window.window_handle();
    let state =
        cx.new(|cx| SshWorkspaceDialogState::new(win_handle, return_focus.clone(), window, cx));
    let focused_once = std::cell::Cell::new(true);
    let state_ret = state.clone();

    window.open_dialog(cx, move |dialog, window, cx| {
        if focused_once.replace(false) {
            state.focus_handle(cx).focus(window, cx);
        }
        let t = theme(cx);
        let snap = state.read(cx);
        let connecting = snap.connecting;
        let has_kh = snap.kh_prompt.is_some();
        let step = snap.step;

        let rf_cancel = return_focus.clone();
        let rf_btn_cancel = return_focus.clone();
        let st_ok = state.clone();
        let st_btn_connect = state.clone();
        let connect_label = if connecting {
            match snap.connect_stage.as_ref() {
                Some(RemoteConnectStage::InstallingCli { relay: false }) => {
                    tr("sshWorkspace.stageInstalling", cx)
                }
                Some(RemoteConnectStage::InstallingCli { relay: true }) => {
                    tr("sshWorkspace.stageInstallingRelay", cx)
                }
                Some(RemoteConnectStage::SyncingConfig) => tr("sshWorkspace.stageSyncing", cx),
                Some(RemoteConnectStage::StartingServe) => tr("sshWorkspace.stageStarting", cx),
                _ => tr("sshWorkspace.connecting", cx),
            }
        } else if step == SshDialogStep::PickDirectory {
            tr("sshWorkspace.openDirBtn", cx)
        } else {
            tr("sshWorkspace.connectBtn", cx)
        };

        dialog
            .centered()
            .width(px(540.0))
            .overlay_closable(false)
            .title(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(IconName::Globe)
                            .size(px(16.0))
                            .text_color(t.accent),
                    )
                    .child(tr("sshWorkspace.title", cx)),
            )
            .on_cancel(move |_, window, cx| {
                if let Some(handle) = &rf_cancel {
                    handle.focus(window, cx);
                }
                true
            })
            .on_ok(move |_, _, cx| {
                st_ok.update(cx, |s, cx| s.submit_primary(cx));
                false
            })
            .child(render_dialog_body(&state, &t, cx))
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_between()
                    .child(
                        pill_btn(
                            "ssh-ws-open-settings",
                            tr("sshWorkspace.openFullSettings", cx),
                            false,
                            &t,
                        )
                        .on_click(|_, window, cx| {
                            window.close_dialog(cx);
                            NavController::open_settings_tab("remote", cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("ssh-ws-cancel-btn")
                                    .ghost()
                                    .debug_selector(|| "ssh-ws-cancel-btn".into())
                                    .label(tr("common.cancel", cx))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        if let Some(handle) = &rf_btn_cancel {
                                            handle.focus(window, cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("ssh-ws-connect-btn")
                                    .primary()
                                    .disabled(connecting || has_kh)
                                    .debug_selector(|| "ssh-ws-connect-btn".into())
                                    .label(connect_label)
                                    .on_click(move |_, _, cx| {
                                        st_btn_connect.update(cx, |s, cx| s.submit_primary(cx));
                                    }),
                            ),
                    ),
            )
    });

    state_ret
}

fn render_dialog_body(
    state: &Entity<SshWorkspaceDialogState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let snap = state.read(cx);
    if let Some(prompt) = snap.kh_prompt.clone() {
        return render_kh_section(state, prompt, t, cx);
    }
    if snap.step == SshDialogStep::PickDirectory {
        return render_dir_browser_step(state, t, cx);
    }

    let hosts = snap.hosts.clone();
    let selected_host = snap.selected_host.clone();
    let creating_new = snap.creating_new;
    let error = snap.error.clone();
    let in_name = snap.in_name.clone();
    let in_host = snap.in_host.clone();
    let in_port = snap.in_port.clone();
    let in_user = snap.in_user.clone();
    let in_cwd = snap.in_cwd.clone();
    let in_password = snap.in_password.clone();
    let st_toggle = state.clone();

    div()
        .id("ssh-ws-dlg-root")
        .debug_selector(|| "ssh-ws-dlg-root".into())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(tr("sshWorkspace.subtitle", cx)),
        )
        .when(!hosts.is_empty(), |col| {
            let toggle_label = if creating_new {
                tr("sshWorkspace.useSavedBtn", cx)
            } else {
                tr("sshWorkspace.newHostBtn", cx)
            };
            col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(t.fg_2)
                            .child(tr("sshWorkspace.savedHosts", cx)),
                    )
                    .child(
                        pill_btn("ssh-ws-toggle-new", toggle_label, false, t).on_click(
                            move |_, _, cx| {
                                st_toggle.update(cx, |s, cx| s.toggle_new_host(cx));
                            },
                        ),
                    ),
            )
        })
        .when(!creating_new && !hosts.is_empty(), |col| {
            col.child(render_saved_host_list(
                state,
                &hosts,
                selected_host.as_deref(),
                t,
            ))
        })
        .when(creating_new || hosts.is_empty(), |col| {
            col.child(render_new_host_form(
                &in_name, &in_host, &in_port, &in_user, t, cx,
            ))
        })
        .child(render_labeled_input(
            "ssh-ws-cwd-input",
            tr("remote.ssh.fieldCwd", cx),
            &in_cwd,
            t,
        ))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(tr("sshWorkspace.cwdHint", cx)),
        )
        .child(render_labeled_input(
            "ssh-ws-pwd-input",
            tr("sshWorkspace.fieldPassword", cx),
            &in_password,
            t,
        ))
        .when_some(error, |col, msg| {
            let err_id = gpui_kit::ElementId::from("ssh-ws-error");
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

fn render_kh_section(
    state: &Entity<SshWorkspaceDialogState>,
    prompt: KnownHostsPrompt,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::AnyElement {
    let st_cancel = state.clone();
    let st_trust = state.clone();
    div()
        .id("ssh-ws-dlg-root")
        .debug_selector(|| "ssh-ws-dlg-root".into())
        .w_full()
        .child(render_known_hosts_card(
            &prompt,
            t,
            cx,
            move |cx| {
                st_cancel.update(cx, |s, cx| {
                    s.kh_prompt = None;
                    cx.notify();
                    cx.refresh_windows();
                });
            },
            move |cx| {
                st_trust.update(cx, |s, cx| s.trust_and_continue(cx));
            },
        ))
        .into_any_element()
}

fn render_saved_host_list(
    state: &Entity<SshWorkspaceDialogState>,
    hosts: &[zhuye_desktop_host::services::connect::RemoteHost],
    selected_host: Option<&str>,
    t: &ZhuyeTheme,
) -> gpui_kit::AnyElement {
    div()
        .id("ssh-ws-host-list")
        .w_full()
        .max_h(px(160.0))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(hosts.iter().map(|h| {
            let active = selected_host == Some(h.name.as_str());
            let name = h.name.clone();
            let row_id = gpui_kit::ElementId::from(gpui_kit::SharedString::from(format!(
                "ssh-ws-host-{}",
                h.name
            )));
            let st_sel = state.clone();
            let endpoint = match &h.user {
                Some(u) if !u.is_empty() => format!("{u}@{}:{}", h.host, h.port),
                _ => format!("{}:{}", h.host, h.port),
            };
            named_debug_selector(
                div()
                    .id(row_id.clone())
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(if active { t.accent } else { t.line })
                    .bg(if active { t.accent_bg } else { t.bg_2 })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.fill))
                    .on_click(move |_, window, cx| {
                        st_sel.update(cx, |s, cx| s.select_host(&name, window, cx));
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Icon::new(IconName::Globe)
                                    .size(px(13.0))
                                    .text_color(if active { t.accent } else { t.fg_3 }),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(h.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(endpoint),
                    ),
                &row_id,
            )
        }))
        .into_any_element()
}

fn render_new_host_form(
    in_name: &Entity<gpui_kit::component::input::InputState>,
    in_host: &Entity<gpui_kit::component::input::InputState>,
    in_port: &Entity<gpui_kit::component::input::InputState>,
    in_user: &Entity<gpui_kit::component::input::InputState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::AnyElement {
    div()
        .p(px(10.0))
        .rounded(px(RADIUS_SM))
        .bg(t.bg_2)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(div().flex_1().child(render_labeled_input(
                    "ssh-ws-name-in",
                    tr("remote.ssh.fieldName", cx),
                    in_name,
                    t,
                )))
                .child(div().flex_1().child(render_labeled_input(
                    "ssh-ws-user-in",
                    tr("remote.ssh.fieldUser", cx),
                    in_user,
                    t,
                ))),
        )
        .child(
            div()
                .flex()
                .gap(px(8.0))
                .child(div().flex_1().child(render_labeled_input(
                    "ssh-ws-host-in",
                    tr("remote.ssh.fieldHost", cx),
                    in_host,
                    t,
                )))
                .child(div().w(px(96.0)).child(render_labeled_input(
                    "ssh-ws-port-in",
                    tr("remote.ssh.fieldPort", cx),
                    in_port,
                    t,
                ))),
        )
        .into_any_element()
}

fn render_labeled_input(
    debug_id: &'static str,
    label: String,
    input: &Entity<gpui_kit::component::input::InputState>,
    t: &ZhuyeTheme,
) -> gpui_kit::AnyElement {
    let elem_id = gpui_kit::ElementId::from(debug_id);
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(label))
        .child(named_debug_selector(
            div().id(elem_id.clone()).child(Input::new(input).small()),
            &elem_id,
        ))
        .into_any_element()
}
