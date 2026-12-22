//! 本机 `zhuye` CLI（锁定 submodule 版本）下载安装、校验与 `gh-proxy` 加速控制卡片。

use gpui_kit::component::switch::Switch;
use gpui_kit::{Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div, px};
use zhuye_desktop_host::error::HostError;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{CliPinPolicy, upstream_submodule_version};

use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

impl RemotePageView {
    pub(super) fn install_or_upgrade_local_cli(&mut self, cx: &mut Context<Self>) {
        if self.cli_busy {
            return;
        }
        self.cli_busy = true;
        cx.notify();
        let pin = if self.local_cli_pin_submodule {
            CliPinPolicy::SubmodulePinned
        } else {
            CliPinPolicy::TrackLatest
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            self.cli_busy = false;
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = match host
                .spawn(async move { services::connect::install_local_cli(Some(pin)).await })
                .await
            {
                Ok(r) => r,
                Err(e) => Err(HostError { msg: e.to_string() }),
            };
            let _ = weak.update(cx, |this, cx| {
                this.cli_busy = false;
                match res {
                    Ok(st) => {
                        let ver = st
                            .installed_version
                            .clone()
                            .unwrap_or_else(|| st.submodule_version.clone());
                        this.local_cli = Some(st);
                        let msg =
                            tr_vars("remote.localCli.installedToast", &[("version", &ver)], cx);
                        ToastDispatch::info(cx, msg);
                    }
                    Err(e) => {
                        this.probe_msg = Some(e.msg.clone());
                        let err_msg =
                            tr_vars("remote.localCli.installFailed", &[("message", &e.msg)], cx);
                        ToastDispatch::error(cx, err_msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_local_cli_version(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = match host
                .spawn(async move {
                    services::connect::run_local_cli_command(&["--version".to_string()], None).await
                })
                .await
            {
                Ok(r) => r,
                Err(e) => Err(HostError { msg: e.to_string() }),
            };
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(out) => {
                        let msg = if out.stdout.trim().is_empty() {
                            out.stderr.trim().to_string()
                        } else {
                            out.stdout.trim().to_string()
                        };
                        this.probe_msg = Some(msg.clone());
                        ToastDispatch::info(cx, msg);
                    }
                    Err(e) => {
                        this.probe_msg = Some(e.msg.clone());
                        ToastDispatch::error(cx, e.msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_local_cli_pin(&mut self, pin: bool, cx: &mut Context<Self>) {
        self.local_cli_pin_submodule = pin;
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let mut cfg = host.agent.remote_config();
            cfg.local_cli_pin_submodule = pin;
            self.config = Some(services::connect::set_remote_config(&host.agent, cfg));
        }
        cx.notify();
    }

    pub(super) fn render_local_cli_and_mirror(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let sub_ver = upstream_submodule_version();
        let st = self.local_cli.as_ref();
        let installed = st.is_some_and(|s| s.installed);
        let matches_sub = st.is_some_and(|s| s.matches_submodule);

        let status_line = match st {
            Some(s) if s.installed => {
                let ver = s.installed_version.as_deref().unwrap_or("unknown");
                let path = s.binary_path.as_deref().unwrap_or("~/.zhuye/bin/zhuye");
                tr_vars(
                    "remote.localCli.installed",
                    &[("version", ver), ("path", path)],
                    cx,
                )
            }
            _ => tr("remote.localCli.missing", cx),
        };
        let (st_bg, st_fg) = if installed && matches_sub {
            (t.ok_bg, t.ok)
        } else if installed {
            (t.warn_bg, t.warn)
        } else {
            (t.fill, t.fg_3)
        };
        let install_label = if self.cli_busy {
            tr("remote.localCli.running", cx)
        } else if installed && !matches_sub {
            tr_vars("remote.localCli.upgradeBtn", &[("version", sub_ver)], cx)
        } else {
            tr("remote.localCli.installBtn", cx)
        };

        div()
            .p(px(14.0))
            .rounded(px(RADIUS_LG))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("remote.localCli.title", cx)),
                    )
                    .child(badge_pill(format!("v{sub_ver}"), st_bg, st_fg, t)),
            )
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(tr_vars(
                        "remote.localCli.subtitle",
                        &[("version", sub_ver)],
                        cx,
                    )),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.bg_2)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(if installed { t.fg_2 } else { t.fg_3 })
                            .child(status_line),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Switch::new("local-cli-pin-sw")
                                            .checked(self.local_cli_pin_submodule)
                                            .on_change(cx.listener(|this, next, _, cx| {
                                                this.set_local_cli_pin(*next, cx);
                                            })),
                                    )
                                    .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(
                                        tr_vars(
                                            "remote.localCli.pinToggle",
                                            &[("version", sub_ver)],
                                            cx,
                                        ),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        pill_btn("local-cli-install-btn", install_label, true, t)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_or_upgrade_local_cli(cx);
                                            })),
                                    )
                                    .child(
                                        pill_btn(
                                            "local-cli-ver-btn",
                                            tr("remote.localCli.runVersionBtn", cx),
                                            false,
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.run_local_cli_version(cx);
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
            .child(self.mirror_accel_bar.clone())
    }
}
