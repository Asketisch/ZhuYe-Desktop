//! SSH 远程开发主机注册表与活跃远程会话控制卡片（表单与行渲染见 `remote_ssh_form.rs`）。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{Context, ParentElement as _, Styled, Window, div, prelude::FluentBuilder as _, px};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::RemoteHost;

use super::known_hosts_dialog::PendingRemoteAction;
use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::stores::ShellUiHandle;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, tr};

impl RemotePageView {
    fn current_password_opt(&self, cx: &gpui_kit::App) -> Option<String> {
        let pw = self
            .ssh_pass_in
            .read(cx)
            .value()
            .trim_end_matches(['\r', '\n'])
            .to_string();
        (!pw.is_empty()).then_some(pw)
    }

    pub(super) fn add_ssh_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.ssh_name_in.read(cx).value().trim().to_string();
        let host = self.ssh_host_in.read(cx).value().trim().to_string();
        let port = self.ssh_port_in.read(cx).value().trim().parse::<u16>().ok();
        let user = self.ssh_user_in.read(cx).value().trim().to_string();
        let ssh_bin = self.ssh_bin_in.read(cx).value().trim().to_string();
        let password = self.current_password_opt(cx);
        let entry = RemoteHost {
            name: name.trim().to_string(),
            host: host.trim().to_string(),
            port: port.unwrap_or(22),
            user: (!user.is_empty()).then_some(user),
            has_password: false,
            sync_local_models: self.sync_local_models,
            default_cwd: None,
            ssh_bin: (!ssh_bin.is_empty()).then_some(ssh_bin),
            auto_upgrade_cli: self.ssh_auto_upgrade_cli,
            bootstrap_strategy: self.ssh_bootstrap_strategy,
        };
        let win_h = window.window_handle();
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn_agent(move |agent| async move {
                    services::connect::save_remote_host_full(&agent, entry, password).await
                })
                .await;
            let _ = win_h.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |this, cx| match res {
                    Ok(Ok(list)) => {
                        this.hosts = list;
                        this.ssh_name_in
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.ssh_host_in
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.ssh_pass_in
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.ssh_bin_in
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                });
            });
        })
        .detach();
    }

    pub(super) fn remove_ssh_host(&self, host_name: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn_agent(move |agent| async move {
                    services::connect::remove_remote_host(&agent, &host_name).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(list)) => {
                    this.hosts = list;
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    pub(super) fn test_ssh_host(&self, host: RemoteHost, cx: &mut Context<Self>) {
        let action = PendingRemoteAction::Test {
            host_name: Some(host.name),
            host: host.host,
            port: host.port,
            user: host.user,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    pub(super) fn bootstrap_ssh_host(&self, name: String, cx: &mut Context<Self>) {
        let action = PendingRemoteAction::Bootstrap {
            host_name: name,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    pub(super) fn connect_ssh_host(&self, name: String, cx: &mut Context<Self>) {
        let cwd = self.ssh_cwd_in.read(cx).value().trim().to_string();
        let action = PendingRemoteAction::Connect {
            host_name: name,
            cwd,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    pub(super) fn resume_ssh_session(
        &self,
        host_name: String,
        sid: String,
        cwd: Option<String>,
        open_chat: bool,
        cx: &mut Context<Self>,
    ) {
        let action = PendingRemoteAction::Resume {
            host_name,
            sid,
            cwd,
            password: self.current_password_opt(cx),
            open_chat,
        };
        self.dispatch_pending_action(action, true, cx);
    }

    pub(super) fn load_ssh_history(&self, host_name: String, cx: &mut Context<Self>) {
        let action = PendingRemoteAction::History {
            host_name,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    pub(super) fn bind_remote_session(&self, sid: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = rt
                .spawn_agent(
                    |agent| async move { services::connect::remote_bind(&agent, &sid).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    pub(super) fn open_remote_chat(&self, sid: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let sid_for_bind = sid.clone();
            let res = rt
                .spawn_agent(|agent| async move {
                    services::connect::remote_bind(&agent, &sid_for_bind).await
                })
                .await;
            let _ = weak.update(cx, |_this, cx| match res {
                Ok(Ok(())) => {
                    if let Some(shell) = cx.try_global::<ShellUiHandle>().cloned() {
                        shell.0.update(cx, |s, cx| s.close_settings(cx));
                    }
                    NavController::open_session(sid, cx);
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    pub(super) fn disconnect_remote_session(&self, sid: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = rt
                .spawn_agent(|agent| async move {
                    services::connect::remote_disconnect(&agent, &sid).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// 渲染 SSH 远程主机注册表（双行带标签表单）与活跃远程会话控制卡片。
    pub(super) fn render_ssh(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(16.0))
            .rounded(px(RADIUS_LG))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(IconName::Globe)
                                    .size(px(15.0))
                                    .text_color(t.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("remote.ssh.title", cx)),
                            ),
                    )
                    .child(badge_pill(
                        format!("{} / {}", self.sessions.len(), self.hosts.len()),
                        t.surface_2,
                        t.fg_3,
                        t,
                    )),
            )
            .child(self.render_ssh_form(t, cx))
            .when_some(self.probe_msg.clone(), |d, msg| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.line)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .child(msg),
                )
            })
            .when(!self.hosts.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_3)
                                .child(tr("remote.ssh.hostsTitle", cx)),
                        )
                        .children(
                            self.hosts
                                .iter()
                                .map(|h| self.render_ssh_host_row(h, t, cx)),
                        ),
                )
            })
            .when(!self.sessions.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_3)
                                .child(tr("remote.ssh.sessionsTitle", cx)),
                        )
                        .children(
                            self.sessions
                                .iter()
                                .map(|s| self.render_remote_session_row(s, t, cx)),
                        ),
                )
            })
            .child(self.render_remote_history_section(t, cx))
    }
}
