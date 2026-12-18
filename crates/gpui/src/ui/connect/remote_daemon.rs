//! iOS / 远端 Daemon 配置、Tailscale 网络状态与 HTTP `/status` 服务器控制卡片。

use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::RemoteConfig;

use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

impl RemotePageView {
    fn save_daemon_cfg(&mut self, cx: &mut Context<Self>) {
        let Some(host_rt) = cx.try_global::<HostRuntime>() else {
            return;
        };
        let host = self.host_in.read(cx).value().trim().to_string();
        let port = self
            .port_in
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .unwrap_or(4732);
        let tok = self.token_in.read(cx).value().trim().to_string();
        let prev = host_rt.agent.remote_config();
        let cfg = RemoteConfig {
            host,
            port,
            auth_token: (!tok.is_empty()).then_some(tok),
            auto_connect: false,
            ..prev
        };
        self.config = Some(services::connect::set_remote_config(&host_rt.agent, cfg));
        let msg = tr("remote.daemonUpdated", cx);
        ToastDispatch::info(cx, msg);
        cx.notify();
    }

    fn toggle_status_server(&self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let running = self.status_port.is_some()
            || services::connect::status_server_state(&host.agent).is_some();
        let port = self.config.as_ref().map(|c| c.port);
        cx.spawn(async move |weak, cx| {
            let next_port = host
                .spawn_agent(|agent| async move {
                    if running {
                        services::connect::status_server_stop(&agent).await;
                        Ok(None)
                    } else {
                        services::connect::status_server_start(&agent, port)
                            .await
                            .map(Some)
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| match next_port {
                Ok(Ok(p)) => {
                    this.status_port = p;
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    /// 渲染 iOS / 远端 Daemon 配置与 Tailscale / HTTP `/status` 状态卡片。
    pub(super) fn render_ios_and_tailscale(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let is_ready = self.config.as_ref().is_some_and(|c| c.is_ready);
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("remote.group.ios", cx)),
                            )
                            .child(badge_pill(
                                if is_ready {
                                    tr("remote.ready", cx)
                                } else {
                                    tr("remote.notConfigured", cx)
                                },
                                if is_ready { t.ok_bg } else { t.fill },
                                if is_ready { t.ok } else { t.fg_3 },
                                t,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .flex_wrap()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(Input::new(&self.host_in)),
                            )
                            .child(div().w(px(88.0)).child(Input::new(&self.port_in)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(Input::new(&self.token_in)),
                            )
                            .child(
                                pill_btn("rem-save", tr("common.save", cx), true, t).on_click(
                                    cx.listener(|this, _, _, cx| this.save_daemon_cfg(cx)),
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("remote.daemonTitle", cx)),
                    )
                    .when_some(self.tailscale.clone(), |d, ts| {
                        d.child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_2)
                                .child(format!(
                                    "installed={} · running={} · dns={} · suggested={}",
                                    ts.installed,
                                    ts.running,
                                    ts.dns_name.unwrap_or_else(|| "—".into()),
                                    ts.suggested_remote_host.unwrap_or_else(|| "—".into()),
                                )),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(self.daemon_cmd.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(
                                match self.status_port {
                                    Some(p) => tr_vars(
                                        "remote.httpListening",
                                        &[("port", p.to_string())],
                                        cx,
                                    ),
                                    None => tr("remote.httpStopped", cx),
                                },
                            ))
                            .child(
                                pill_btn(
                                    "rem-stat-toggle",
                                    if self.status_port.is_some() {
                                        tr("remote.stopStatus", cx)
                                    } else {
                                        tr("remote.startStatus", cx)
                                    },
                                    self.status_port.is_some(),
                                    t,
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.toggle_status_server(cx)),
                                ),
                            ),
                    ),
            )
    }
}
