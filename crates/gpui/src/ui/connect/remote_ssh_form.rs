//! SSH 主机新增双行表单与主机列表行渲染（从 `remote_ssh.rs` 拆分，守住 ≤ 500 行）。

use gpui_kit::component::input::Input;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::connect::{
    BootstrapStrategy, RemoteHost, upstream_submodule_version,
};

use super::remote_overview::labeled_field;
use super::remote_page::RemotePageView;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, icon_btn, pill_btn, tr, tr_vars};

impl RemotePageView {
    pub(super) fn render_ssh_form(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(8.0))
                    .child(div().w(px(124.0)).child(labeled_field(
                        tr("remote.ssh.fieldName", cx),
                        Input::new(&self.ssh_name_in).small(),
                        t,
                    )))
                    .child(div().flex_1().min_w(px(160.0)).child(labeled_field(
                        tr("remote.ssh.fieldHost", cx),
                        Input::new(&self.ssh_host_in).small(),
                        t,
                    )))
                    .child(div().w(px(76.0)).child(labeled_field(
                        tr("remote.ssh.fieldPort", cx),
                        Input::new(&self.ssh_port_in).small(),
                        t,
                    )))
                    .child(div().w(px(110.0)).child(labeled_field(
                        tr("remote.ssh.fieldUser", cx),
                        Input::new(&self.ssh_user_in).small(),
                        t,
                    )))
                    .child(div().w(px(140.0)).child(labeled_field(
                        tr("sshWorkspace.fieldPassword", cx),
                        Input::new(&self.ssh_pass_in).small(),
                        t,
                    )))
                    .child(
                        pill_btn("ssh-add", tr("remote.ssh.addHost", cx), true, t).on_click(
                            cx.listener(|this, _, window, cx| this.add_ssh_host(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w(px(180.0)).child(labeled_field(
                        tr("remote.ssh.fieldCwd", cx),
                        Input::new(&self.ssh_cwd_in).small(),
                        t,
                    )))
                    .child(div().w(px(190.0)).child(labeled_field(
                        tr("remote.ssh.fieldSshBin", cx),
                        Input::new(&self.ssh_bin_in).small(),
                        t,
                    )))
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
                    )
                    .child(
                        pill_btn(
                            "ssh-auto-upgrade",
                            tr_vars(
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
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("remote.ssh.strategyLabel", cx)),
                    )
                    .child(
                        div()
                            .p(px(2.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.bg)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_wrap()
                            .gap(px(2.0))
                            .child(
                                pill_btn(
                                    "ssh-strategy-auto",
                                    tr("remote.ssh.strategyAuto", cx),
                                    self.ssh_bootstrap_strategy == BootstrapStrategy::Auto,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.ssh_bootstrap_strategy = BootstrapStrategy::Auto;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "ssh-strategy-relay",
                                    tr("remote.ssh.strategyRelayFirst", cx),
                                    self.ssh_bootstrap_strategy
                                        == BootstrapStrategy::DesktopRelayFirst,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.ssh_bootstrap_strategy =
                                            BootstrapStrategy::DesktopRelayFirst;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "ssh-strategy-remote",
                                    tr("remote.ssh.strategyRemoteOnly", cx),
                                    self.ssh_bootstrap_strategy == BootstrapStrategy::RemoteOnly,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.ssh_bootstrap_strategy = BootstrapStrategy::RemoteOnly;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
    }

    pub(super) fn render_ssh_host_row(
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
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(h.name.clone()),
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
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .truncate()
                            .child(format!(
                                "{}@{}:{}",
                                h.user.as_deref().unwrap_or("default"),
                                h.host,
                                h.port
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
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
