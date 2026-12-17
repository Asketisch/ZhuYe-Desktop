//! Tailscale 同账户账号徽章、共享策略开关与同账号设备共享工作区网格卡片。

use gpui_kit::component::switch::Switch;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    BootstrapStrategy, DiscoveredTailscalePeer, RemoteHost, TailscaleTrustMode,
};

use super::remote_page::RemotePageView;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::tailscale_workspace_dialog::open_tailscale_workspace_dialog;
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, badge_pill, pill_btn, tr, tr_vars};

impl RemotePageView {
    pub(super) fn refresh_tailscale_mesh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if self.mesh_scanning {
            return;
        }
        self.mesh_scanning = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let Ok(discovery) = host
                .spawn_agent(|agent| async move {
                    services::connect::discover_tailscale_mesh(&agent).await
                })
                .await
            else {
                let _ = weak.update(cx, |this, cx| {
                    this.mesh_scanning = false;
                    cx.notify();
                });
                return;
            };
            let _ = weak.update(cx, |this, cx| {
                this.mesh_scanning = false;
                this.tailscale = Some(discovery.local_status.clone());
                this.status_port = discovery.local_server_port;
                this.mesh = Some(discovery);
                cx.notify();
            });
        })
        .detach();
    }

    fn update_sharing_policy<F>(&mut self, mutate: F, cx: &mut Context<Self>)
    where
        F: FnOnce(&mut services::connect::RemoteConfig),
    {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let mut cfg = host.agent.remote_config();
        mutate(&mut cfg);
        self.share_workspaces = cfg.share_workspaces;
        self.auto_start_daemon = cfg.auto_start_daemon;
        self.allow_remote_write = cfg.allow_remote_write;
        self.trust_mode = cfg.trust_mode;
        self.config = Some(services::connect::set_remote_config(&host.agent, cfg));
        cx.notify();
    }

    fn add_peer_as_ssh_host(&mut self, peer: &DiscoveredTailscalePeer, cx: &mut Context<Self>) {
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
        match services::connect::save_remote_host_full(entry, None) {
            Ok(list) => {
                self.hosts = list;
                let msg = tr_vars("remote.mesh.addedSshToast", &[("name", &name)], cx);
                ToastDispatch::info(cx, msg);
                cx.notify();
            }
            Err(e) => ToastDispatch::error(cx, e.msg),
        }
    }

    pub(super) fn render_tailscale_mesh(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let token = cx
            .try_global::<HostRuntime>()
            .and_then(|h| h.agent.remote_config().auth_token);
        let ts_ref = self.tailscale.as_ref();
        let signed_in_line = ts_ref.and_then(|ts| ts.self_user.as_ref()).map(|u| {
            let tailnet = ts_ref
                .and_then(|s| s.tailnet_name.as_deref())
                .unwrap_or("tailnet");
            tr_vars(
                "remote.mesh.signedIn",
                &[("user", u.login_name.as_str()), ("tailnet", tailnet)],
                cx,
            )
        });
        let peers = self
            .mesh
            .as_ref()
            .map(|m| m.peers.clone())
            .unwrap_or_default();

        div()
            .p(px(14.0))
            .rounded(px(RADIUS_MD))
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
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("remote.mesh.title", cx)),
                            )
                            .child(match &signed_in_line {
                                Some(line) => badge_pill(line.clone(), t.ok_bg, t.ok, t),
                                None => badge_pill(
                                    tr("remote.mesh.signedOut", cx),
                                    t.surface_2,
                                    t.fg_3,
                                    t,
                                ),
                            }),
                    )
                    .child(
                        pill_btn(
                            "remote-mesh-scan",
                            if self.mesh_scanning {
                                tr("remote.mesh.scanning", cx)
                            } else {
                                tr("remote.mesh.refresh", cx)
                            },
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_tailscale_mesh(cx);
                        })),
                    ),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(14.0))
                            .child(switch_item(
                                "mesh-share-sw",
                                self.share_workspaces,
                                tr("remote.mesh.shareWorkspaces", cx),
                                t,
                                cx.listener(|this, next: &bool, _, cx| {
                                    let v = *next;
                                    this.update_sharing_policy(|c| c.share_workspaces = v, cx);
                                }),
                            ))
                            .child(switch_item(
                                "mesh-autostart-sw",
                                self.auto_start_daemon,
                                tr("remote.mesh.autoStartDaemon", cx),
                                t,
                                cx.listener(|this, next: &bool, _, cx| {
                                    let v = *next;
                                    this.update_sharing_policy(|c| c.auto_start_daemon = v, cx);
                                }),
                            ))
                            .child(switch_item(
                                "mesh-write-sw",
                                self.allow_remote_write,
                                tr("remote.mesh.allowRemoteWrite", cx),
                                t,
                                cx.listener(|this, next: &bool, _, cx| {
                                    let v = *next;
                                    this.update_sharing_policy(|c| c.allow_remote_write = v, cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_3)
                                    .child(tr("remote.mesh.trustLabel", cx)),
                            )
                            .child(
                                pill_btn(
                                    "mesh-trust-auto",
                                    tr("remote.mesh.trustSameUserAuto", cx),
                                    self.trust_mode == TailscaleTrustMode::SameUserAuto,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.update_sharing_policy(
                                            |c| c.trust_mode = TailscaleTrustMode::SameUserAuto,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mesh-trust-plus",
                                    tr("remote.mesh.trustSameUserToken", cx),
                                    self.trust_mode == TailscaleTrustMode::SameUserPlusToken,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.update_sharing_policy(
                                            |c| {
                                                c.trust_mode = TailscaleTrustMode::SameUserPlusToken
                                            },
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "mesh-trust-tok",
                                    tr("remote.mesh.trustTokenOnly", cx),
                                    self.trust_mode == TailscaleTrustMode::TokenOnly,
                                    t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.update_sharing_policy(
                                            |c| c.trust_mode = TailscaleTrustMode::TokenOnly,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            )
            .when(peers.is_empty(), |this| {
                this.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(tr("remote.mesh.noPeers", cx)),
                )
            })
            .children(
                peers
                    .into_iter()
                    .enumerate()
                    .map(|(idx, peer)| self.render_peer_card(idx, peer, token.clone(), t, cx)),
            )
    }

    fn render_peer_card(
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
            format!("{} ({})", peer.host_name, peer.os)
        } else {
            peer.display_name.clone()
        };

        div()
            .p(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.line)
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
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg)
                                    .child(title),
                            )
                            .when(peer.same_user, |d| {
                                d.child(badge_pill(
                                    tr("remote.mesh.sameUserBadge", cx),
                                    t.accent_soft,
                                    t.accent,
                                    t,
                                ))
                            })
                            .child(if peer.service_reachable {
                                badge_pill(tr("remote.mesh.onlineBadge", cx), t.ok_bg, t.ok, t)
                            } else {
                                badge_pill(
                                    tr("remote.mesh.offlineServiceBadge", cx),
                                    t.surface,
                                    t.fg_3,
                                    t,
                                )
                            }),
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
                        let ws_label = format!("{} ({})", ws.label, ws.path);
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

fn switch_item(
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
        .gap(px(6.0))
        .child(Switch::new(id).checked(checked).on_change(on_change))
        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(label))
}
