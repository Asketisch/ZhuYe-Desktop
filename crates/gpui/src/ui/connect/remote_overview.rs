//! 远程控制页顶部概览 KPI 条、扩展门控引导卡与带标签表单原语。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, px,
};

use super::remote_page::RemotePageView;
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{pill_btn, tr};

/// 可复用带标签输入容器（对齐 `ssh_workspace_dialog.rs`）。
pub(super) fn labeled_field(
    label: String,
    child: impl IntoElement,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .min_w(px(0.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(t.fg_3)
                .child(label),
        )
        .child(child)
}

/// 概览条单颗轻量状态 KPI 卡。
fn kpi_tile(
    label: String,
    value: String,
    dot_color: gpui_kit::Hsla,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w(px(160.0))
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(dot_color))
                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(label)),
        )
        .child(
            div()
                .text_size(px(t.fs_sm))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .truncate()
                .child(value),
        )
}

impl RemotePageView {
    pub(super) fn render_overview_strip(
        &self,
        t: &ZhuyeTheme,
        cx: &Context<Self>,
    ) -> gpui_kit::Div {
        let (srv_val, srv_dot) = match self.status_port {
            Some(p) => (format!(":{p}"), t.ok),
            None => (tr("remote.httpStopped", cx), t.fg_4),
        };
        let (ts_val, ts_dot) = match self.tailscale.as_ref().and_then(|s| s.self_user.as_ref()) {
            Some(u) => (u.login_name.clone(), t.ok),
            None if self.tailscale.as_ref().is_some_and(|s| s.running) => {
                (tr("remote.running", cx), t.warn)
            }
            None => (tr("remote.mesh.signedOut", cx), t.fg_4),
        };
        let total_peers = self.mesh.as_ref().map_or(0, |m| m.peers.len());
        let online_peers = self.mesh.as_ref().map_or(0, |m| {
            m.peers.iter().filter(|p| p.service_reachable).count()
        });
        let peer_dot = if online_peers > 0 { t.ok } else { t.fg_4 };
        let active_sess = self.sessions.iter().filter(|s| s.connected).count();
        let sess_dot = if active_sess > 0 { t.accent } else { t.fg_4 };

        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(10.0))
            .child(kpi_tile(tr("remote.endpoint", cx), srv_val, srv_dot, t))
            .child(kpi_tile("Tailscale".into(), ts_val, ts_dot, t))
            .child(kpi_tile(
                tr("remote.mesh.title", cx),
                format!("{online_peers} / {total_peers}"),
                peer_dot,
                t,
            ))
            .child(kpi_tile(
                tr("remote.ssh.sessionsTitle", cx),
                format!("{active_sess} / {}", self.hosts.len()),
                sess_dot,
                t,
            ))
    }

    pub(super) fn render_remote_ext_gate(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let desc = if self.remote_ext_installed {
            tr("remote.ext.gateDescDisabled", cx)
        } else {
            tr("remote.ext.gateDescNotInstalled", cx)
        };
        let action_label = if self.remote_ext_installing {
            tr("marketplace.rcInstallingBtn", cx)
        } else if self.remote_ext_installed {
            tr("marketplace.rcEnableBtn", cx)
        } else {
            tr("marketplace.rcInstallReleaseBtn", cx)
        };
        div()
            .id("remote-ext-gate")
            .debug_selector(|| "remote-ext-gate".into())
            .p(px(22.0))
            .rounded(px(RADIUS_LG))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(38.0))
                            .h(px(38.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::Globe)
                                    .size(px(18.0))
                                    .text_color(t.accent),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("remote.ext.gateTitle", cx)),
                            )
                            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(desc)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        pill_btn("remote-ext-quick-action", action_label, true, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.quick_install_or_enable(cx);
                            }),
                        ),
                    )
                    .child(
                        pill_btn(
                            "remote-ext-open-marketplace",
                            tr("remote.ext.openMarketplaceBtn", cx),
                            false,
                            t,
                        )
                        .on_click(|_, _, cx| {
                            NavController::navigate(NavRoute::Marketplace, cx);
                        }),
                    ),
            )
    }
}
