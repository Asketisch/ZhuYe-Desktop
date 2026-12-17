//! SSH 远程开发主机注册表与活跃远程会话控制卡片。

use gpui_kit::component::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    BootstrapStrategy, RemoteHost, upstream_submodule_version,
};

use super::known_hosts_dialog::PendingRemoteAction;
use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::stores::ShellUiHandle;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr};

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

    fn add_ssh_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.ssh_name_in.read(cx).value().trim().to_string();
        let host = self.ssh_host_in.read(cx).value().trim().to_string();
        let port = self.ssh_port_in.read(cx).value().trim().parse::<u16>().ok();
        let user = self.ssh_user_in.read(cx).value().trim().to_string();
        let ssh_bin = self.ssh_bin_in.read(cx).value().trim().to_string();
        let password = self.current_password_opt(cx);
        let valid_name = name.trim().to_string();
        let valid_host = host.trim().to_string();
        let entry = RemoteHost {
            name: valid_name,
            host: valid_host,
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

    fn remove_ssh_host(&self, host_name: String, cx: &mut Context<Self>) {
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

    fn test_ssh_host(&self, host: RemoteHost, cx: &mut Context<Self>) {
        let action = PendingRemoteAction::Test {
            host_name: Some(host.name),
            host: host.host,
            port: host.port,
            user: host.user,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    fn bootstrap_ssh_host(&self, name: String, cx: &mut Context<Self>) {
        let action = PendingRemoteAction::Bootstrap {
            host_name: name,
            password: self.current_password_opt(cx),
        };
        self.dispatch_pending_action(action, true, cx);
    }

    fn connect_ssh_host(&self, name: String, cx: &mut Context<Self>) {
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

    fn load_ssh_history(&self, host_name: String, cx: &mut Context<Self>) {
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

    /// 渲染 SSH 远程主机注册表与活跃远程会话卡片。
    pub(super) fn render_ssh(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg)
                    .child(tr("remote.ssh.title", cx)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .flex_wrap()
                    .child(div().w(px(120.0)).child(Input::new(&self.ssh_name_in)))
                    .child(div().flex_1().child(Input::new(&self.ssh_host_in)))
                    .child(div().w(px(70.0)).child(Input::new(&self.ssh_port_in)))
                    .child(div().w(px(110.0)).child(Input::new(&self.ssh_user_in)))
                    .child(div().w(px(140.0)).child(Input::new(&self.ssh_pass_in)))
                    .child(
                        pill_btn("ssh-add", tr("remote.ssh.addHost", cx), true, t).on_click(
                            cx.listener(|this, _, window, cx| this.add_ssh_host(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(80.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("remote.ssh.cwdLabel", cx)),
                    )
                    .child(div().flex_1().child(Input::new(&self.ssh_cwd_in)))
                    .child(div().w(px(190.0)).child(Input::new(&self.ssh_bin_in)))
                    .child(
                        pill_btn(
                            "ssh-sync-models",
                            tr("remote.ssh.syncModels", cx),
                            self.sync_local_models,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sync_local_models = !this.sync_local_models;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        pill_btn(
                            "ssh-auto-upgrade",
                            crate::ui::primitives::tr_vars(
                                "remote.ssh.autoUpgradeCli",
                                &[("version", upstream_submodule_version())],
                                cx,
                            ),
                            self.ssh_auto_upgrade_cli,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ssh_auto_upgrade_cli = !this.ssh_auto_upgrade_cli;
                            cx.notify();
                        })),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("remote.ssh.strategyLabel", cx)),
                    )
                    .child(
                        pill_btn(
                            "ssh-strategy-auto",
                            tr("remote.ssh.strategyAuto", cx),
                            self.ssh_bootstrap_strategy == BootstrapStrategy::Auto,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ssh_bootstrap_strategy = BootstrapStrategy::Auto;
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "ssh-strategy-relay",
                            tr("remote.ssh.strategyRelayFirst", cx),
                            self.ssh_bootstrap_strategy == BootstrapStrategy::DesktopRelayFirst,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ssh_bootstrap_strategy = BootstrapStrategy::DesktopRelayFirst;
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "ssh-strategy-remote",
                            tr("remote.ssh.strategyRemoteOnly", cx),
                            self.ssh_bootstrap_strategy == BootstrapStrategy::RemoteOnly,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ssh_bootstrap_strategy = BootstrapStrategy::RemoteOnly;
                            cx.notify();
                        })),
                    ),
            )
            .when_some(self.probe_msg.clone(), |d, msg| {
                d.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.surface_2)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .child(msg),
                )
            })
            .children(
                self.hosts
                    .iter()
                    .map(|h| self.render_ssh_host_row(h, t, cx)),
            )
            .children(
                self.sessions
                    .iter()
                    .map(|s| self.render_remote_session_row(s, t, cx)),
            )
            .child(self.render_remote_history_section(t, cx))
    }

    fn render_ssh_host_row(
        &self,
        h: &RemoteHost,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let h_test = h.clone();
        let h_boot = h.name.clone();
        let h_hist = h.name.clone();
        let h_conn = h.name.clone();
        let h_del = h.name.clone();
        div()
            .p(px(8.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(format!(
                                "{} — {}@{}:{}",
                                h.name,
                                h.user.as_deref().unwrap_or("default"),
                                h.host,
                                h.port
                            )),
                    )
                    .when(h.has_password, |r| {
                        r.child(badge_pill(
                            tr("remote.ssh.passSaved", cx),
                            t.surface_2,
                            t.fg_3,
                            t,
                        ))
                    })
                    .when(h.sync_local_models, |r| {
                        r.child(badge_pill(
                            tr("remote.ssh.syncModels", cx),
                            t.accent_soft,
                            t.accent,
                            t,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-tst-{}", h.name)),
                            tr("remote.ssh.test", cx),
                            false,
                            t,
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.test_ssh_host(h_test.clone(), cx)
                            }),
                        ),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-boot-{}", h.name)),
                            tr("remote.ssh.bootstrap", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bootstrap_ssh_host(h_boot.clone(), cx)
                        })),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-hist-{}", h.name)),
                            tr("remote.ssh.loadHistory", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.load_ssh_history(h_hist.clone(), cx)
                        })),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-con-{}", h.name)),
                            tr("remote.ssh.connect", cx),
                            true,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connect_ssh_host(h_conn.clone(), cx)
                        })),
                    )
                    .child(
                        icon_btn(
                            gpui_kit::SharedString::from(format!("ssh-rm-{}", h.name)),
                            IconName::Delete,
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_ssh_host(h_del.clone(), cx);
                        })),
                    ),
            )
    }
}
