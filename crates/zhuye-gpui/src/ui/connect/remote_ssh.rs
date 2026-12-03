//! SSH 远程开发主机注册表与活跃远程会话控制卡片。

use gpui_kit::component::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{RemoteHost, RemoteSessionInfo};

use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr, tr_vars};

impl RemotePageView {
    fn add_ssh_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.ssh_name_in.read(cx).value().trim().to_string();
        let host = self.ssh_host_in.read(cx).value().trim().to_string();
        let port = self.ssh_port_in.read(cx).value().trim().parse::<u16>().ok();
        let user = self.ssh_user_in.read(cx).value().trim().to_string();
        match services::connect::save_remote_host(
            name,
            host,
            port,
            (!user.is_empty()).then_some(user),
        ) {
            Ok(list) => {
                self.hosts = list;
                self.ssh_name_in
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.ssh_host_in
                    .update(cx, |s, cx| s.set_value("", window, cx));
                cx.notify();
            }
            Err(e) => ToastDispatch::error(cx, e.msg),
        }
    }

    fn test_ssh_host(&self, host: RemoteHost, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = rt
                .tokio
                .spawn(async move {
                    services::connect::test_remote_host(host.host, Some(host.port), host.user).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.probe_msg = Some(match res {
                    Ok(Ok(v)) => tr_vars("remote.ssh.probeOk", &[("val", v)], cx),
                    Ok(Err(e)) => e.msg,
                    Err(e) => e.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn bootstrap_ssh_host(&self, name: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = rt
                .tokio
                .spawn(
                    async move { services::connect::bootstrap_remote_host(&rt.agent, &name).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.probe_msg = Some(match res {
                    Ok(Ok(v)) => tr_vars("remote.ssh.bootOk", &[("val", v)], cx),
                    Ok(Err(e)) => e.msg,
                    Err(e) => e.to_string(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn connect_ssh_host(&self, name: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let cwd = self.ssh_cwd_in.read(cx).value().trim().to_string();
        cx.spawn(async move |weak, cx| {
            let res = rt
                .tokio
                .spawn(
                    async move { services::connect::remote_connect(&rt.agent, &name, &cwd).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(sid)) => {
                    let msg = tr_vars("remote.ssh.connectedSid", &[("sid", sid)], cx);
                    ToastDispatch::info(cx, msg);
                    this.refresh(cx);
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    fn bind_remote_session(&self, sid: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = rt
                .tokio
                .spawn(async move { services::connect::remote_bind(&rt.agent, &sid).await })
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    fn disconnect_remote_session(&self, sid: String, cx: &mut Context<Self>) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = rt
                .tokio
                .spawn(async move { services::connect::remote_disconnect(&rt.agent, &sid).await })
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
                    .child(div().flex_1().child(Input::new(&self.ssh_cwd_in))),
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
    }

    fn render_ssh_host_row(
        &self,
        h: &RemoteHost,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let h_test = h.clone();
        let h_boot = h.name.clone();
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
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-tst-{}", h.name)),
                            "探测",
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
                            "引导安装",
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bootstrap_ssh_host(h_boot.clone(), cx)
                        })),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("ssh-con-{}", h.name)),
                            "连接",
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
                            if let Ok(list) = services::connect::remove_remote_host(&h_del) {
                                this.hosts = list;
                                cx.notify();
                            }
                        })),
                    ),
            )
    }

    fn render_remote_session_row(
        &self,
        s: &RemoteSessionInfo,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let sid_b = s.sid.clone();
        let sid_d = s.sid.clone();
        div()
            .p(px(8.0))
            .rounded(px(RADIUS_SM))
            .bg(t.surface_2)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(format!("{} ({}) · {}", s.host, s.sid, s.cwd)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .when(s.is_foreground, |r| {
                        r.child(badge_pill(
                            tr("remote.ssh.foreground", cx),
                            t.accent_soft,
                            t.accent,
                            t,
                        ))
                    })
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("rs-bind-{}", s.sid)),
                            tr("remote.ssh.setForeground", cx),
                            !s.is_foreground,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.bind_remote_session(sid_b.clone(), cx)
                        })),
                    )
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("rs-disc-{}", s.sid)),
                            tr("remote.ssh.disconnect", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.disconnect_remote_session(sid_d.clone(), cx)
                        })),
                    ),
            )
    }
}
