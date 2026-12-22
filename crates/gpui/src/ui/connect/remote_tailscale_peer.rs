//! Tailscale 对端节点卡片与共享权限开关行渲染（从 `remote_tailscale_mesh.rs` 拆出，守住 ≤ 500 行）。

use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    BootstrapStrategy, DiscoveredTailscalePeer, RemoteHost,
};

use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::tailscale_workspace_dialog::open_tailscale_workspace_dialog;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

impl RemotePageView {
    pub(super) fn add_peer_as_ssh_host(
        &mut self,
        peer: &DiscoveredTailscalePeer,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = if !peer.host_name.trim().is_empty() {
            peer.host_name.trim().to_string()
        } else {
            peer.node_id.clone()
        };
        let target = if !peer.dns_name.trim().is_empty() {
            peer.dns_name.trim_end_matches('.').to_string()
        } else if let Some(ip4) = peer.tailscale_ips.first() {
            ip4.clone()
        } else {
            peer.display_name.clone()
        };
        let entry = RemoteHost {
            name: name.clone(),
            host: target,
            port: 22,
            user: None,
            has_password: false,
            sync_local_models: true,
            default_cwd: peer.workspaces.first().map(|w| w.path.clone()),
            ssh_bin: None,
            auto_upgrade_cli: true,
            bootstrap_strategy: BootstrapStrategy::DesktopRelayFirst,
        };
        cx.spawn(async move |weak, cx| {
            let res = rt
                .spawn_agent(move |agent| async move {
                    services::connect::save_remote_host_full(&agent, entry, None).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(list)) => {
                    this.hosts = list;
                    let msg = tr_vars("remote.mesh.addedSshToast", &[("name", &name)], cx);
                    ToastDispatch::info(cx, msg);
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    pub(super) fn render_peer_card(
        &self,
        idx: usize,
        peer: DiscoveredTailscalePeer,
        token: Option<String>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let ep = peer.to_endpoint(token);
        let ep_for_browse = ep.clone();
        let peer_ssh = peer.clone();
        let title = if !peer.host_name.is_empty() {
            peer.host_name.clone()
        } else {
            peer.display_name.clone()
        };
        let ips_text = if peer.tailscale_ips.is_empty() {
            ep.base_url.clone()
        } else {
            peer.tailscale_ips.join(" · ")
        };
        let (lat_bg, lat_fg) = match peer.latency_ms {
            Some(ms) if ms < 60 => (t.ok_bg, t.ok),
            Some(ms) if ms < 200 => (t.warn_bg, t.warn),
            _ => (t.surface, t.fg_3),
        };
        let latency_label = peer.latency_ms.map(|ms| format!("{ms} ms"));
        let probe_err = peer.probe_error.clone();

        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.bg_2)
            .border_1()
            .border_color(if peer.service_reachable {
                t.line_2
            } else {
                t.line
            })
            .flex()
            .flex_col()
            .gap(px(8.0))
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
                            .flex_1()
                            .min_w(px(200.0))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(7.0))
                                            .h(px(7.0))
                                            .rounded_full()
                                            .bg(if peer.service_reachable { t.ok } else { t.fg_4 }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_sm))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(t.fg)
                                            .child(title),
                                    )
                                    .when(!peer.os.is_empty(), |d| {
                                        d.child(badge_pill(peer.os.clone(), t.surface, t.fg_3, t))
                                    })
                                    .when(peer.same_user, |d| {
                                        d.child(badge_pill(
                                            tr("remote.mesh.sameUserBadge", cx),
                                            t.accent_soft,
                                            t.accent,
                                            t,
                                        ))
                                    })
                                    .child(if peer.service_reachable {
                                        badge_pill(
                                            tr("remote.mesh.onlineBadge", cx),
                                            t.ok_bg,
                                            t.ok,
                                            t,
                                        )
                                    } else {
                                        badge_pill(
                                            tr("remote.mesh.offlineServiceBadge", cx),
                                            t.surface,
                                            t.fg_3,
                                            t,
                                        )
                                    })
                                    .when_some(latency_label, |d, lat| {
                                        d.child(badge_pill(lat, lat_bg, lat_fg, t))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_4)
                                    .truncate()
                                    .child(ips_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .when(peer.service_reachable, |d| {
                                d.child(
                                    pill_btn(
                                        format!("mesh-peer-browse-{idx}"),
                                        tr("remote.mesh.browsePeer", cx),
                                        true,
                                        t,
                                    )
                                    .on_click(
                                        move |_, window: &mut Window, cx| {
                                            open_tailscale_workspace_dialog(
                                                ep_for_browse.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    ),
                                )
                            })
                            .child(
                                pill_btn(
                                    format!("mesh-peer-ssh-{idx}"),
                                    tr("remote.mesh.addSshHost", cx),
                                    false,
                                    t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.add_peer_as_ssh_host(&peer_ssh, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .when(!peer.service_reachable, |d| {
                d.when_some(probe_err, |d2, err| {
                    d2.child(
                        div()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.warn_bg)
                            .text_size(px(t.fs_xs))
                            .text_color(t.warn)
                            .child(err),
                    )
                })
            })
            .when(peer.service_reachable && peer.workspaces.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("remote.mesh.noSharedDirs", cx)),
                )
            })
            .when(!peer.workspaces.is_empty(), |d| {
                d.child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                    peer.workspaces.into_iter().enumerate().map(|(w_idx, ws)| {
                        let ep_c = ep.clone();
                        let ws_path = ws.path.clone();
                        let ws_label = format!("{} · {}", ws.label, ws.path);
                        pill_btn(format!("mesh-ws-{idx}-{w_idx}"), ws_label, false, t).on_click(
                            move |_, _, cx| {
                                NavController::open_tailscale_workspace_new_chat(
                                    ep_c.clone(),
                                    ws_path.clone(),
                                    Some(true),
                                    cx,
                                );
                            },
                        )
                    }),
                ))
            })
    }
}

pub(super) fn switch_item(
    id: &'static str,
    checked: bool,
    label: String,
    t: &ZhuyeTheme,
    on_change: impl Fn(&bool, &mut Window, &mut gpui_kit::App) + 'static,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .child(Switch::new(id).checked(checked).on_change(on_change))
        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(label))
}
