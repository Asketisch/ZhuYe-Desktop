//! Tailscale 同账户账号徽章、共享策略开关与同账号设备网格发现（支持手动 `IP[:port]` 直连探测）。

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{TailscaleMeshDiscovery, TailscaleTrustMode};

use super::remote_page::RemotePageView;
use super::remote_tailscale_peer::switch_item;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_SM, ZhuyeTheme};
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
            let res = host
                .spawn_agent(|agent| async move {
                    services::connect::discover_tailscale_mesh(&agent).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.mesh_scanning = false;
                match res {
                    Ok(Ok(discovery)) => {
                        this.tailscale = Some(discovery.local_status.clone());
                        this.status_port = discovery.local_server_port;
                        this.mesh = Some(discovery);
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn probe_manual_peer(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let target = self.manual_peer_in.read(cx).value().trim().to_string();
        if target.is_empty() || self.probing_manual {
            return;
        }
        self.probing_manual = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let target_c = target.clone();
            let res = host
                .spawn_agent(|agent| async move {
                    let peer =
                        services::connect::probe_manual_tailscale_peer(&agent, &target_c, None)
                            .await?;
                    let mut cfg = agent.remote_config();
                    let list: Vec<String> = cfg
                        .manual_peers
                        .split([',', ';', '\n'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    if !list.iter().any(|p| p == &target_c) {
                        let mut next = list;
                        next.push(target_c);
                        cfg.manual_peers = next.join(",");
                        services::connect::set_remote_config(&agent, cfg);
                    }
                    Ok::<_, zhuye_desktop_host::error::HostError>(peer)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.probing_manual = false;
                match res {
                    Ok(Ok(peer)) => {
                        let peer_name = if !peer.host_name.is_empty() {
                            peer.host_name.clone()
                        } else {
                            peer.display_name.clone()
                        };
                        let mesh = this.mesh.get_or_insert_with(|| TailscaleMeshDiscovery {
                            local_status: this.tailscale.clone().unwrap_or_default(),
                            local_server_port: this.status_port,
                            local_shared_workspaces: Vec::new(),
                            peers: Vec::new(),
                        });
                        if let Some(slot) =
                            mesh.peers.iter_mut().find(|p| p.node_id == peer.node_id)
                        {
                            *slot = peer;
                        } else {
                            mesh.peers.push(peer);
                        }
                        let msg = tr_vars("remote.mesh.probeManualOk", &[("name", peer_name)], cx);
                        ToastDispatch::info(cx, msg);
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_sharing_policy<F>(&mut self, mutate: F, cx: &mut Context<Self>)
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
        self.enable_mobile_web = cfg.enable_mobile_web;
        self.allow_remote_write = cfg.allow_remote_write;
        self.trust_mode = cfg.trust_mode;
        self.config = Some(services::connect::set_remote_config(&host.agent, cfg));
        cx.notify();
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
        let local_ips = ts_ref.and_then(|ts| {
            let mut ips = ts.ipv4.clone();
            for ip6 in &ts.ipv6 {
                if !ips.contains(ip6) {
                    ips.push(ip6.clone());
                }
            }
            (!ips.is_empty()).then(|| ips.join(", "))
        });
        let cli_inactive = ts_ref.is_some_and(|ts| !ts.installed || !ts.running);
        let peers = self
            .mesh
            .as_ref()
            .map(|m| m.peers.clone())
            .unwrap_or_default();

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
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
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
                            })
                            .when_some(local_ips, |d, ips| {
                                d.child(badge_pill(
                                    tr_vars("remote.mesh.localIpsLabel", &[("ips", ips)], cx),
                                    t.surface_2,
                                    t.fg_2,
                                    t,
                                ))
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
            .when(cli_inactive, |d| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.warn_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.warn)
                        .child(tr("remote.mesh.cliNotRunning", cx)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(Input::new(&self.manual_peer_in).small()),
                    )
                    .child(
                        pill_btn(
                            "rem-manual-probe",
                            if self.probing_manual {
                                tr("remote.mesh.probing", cx)
                            } else {
                                tr("remote.mesh.manualProbeBtn", cx)
                            },
                            true,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.probe_manual_peer(cx);
                        })),
                    ),
            )
            .child(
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
                            .flex_row()
                            .flex_wrap()
                            .gap(px(16.0))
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
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg_3)
                                    .child(tr("remote.mesh.trustLabel", cx)),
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
                                            "mesh-trust-auto",
                                            tr("remote.mesh.trustSameUserAuto", cx),
                                            self.trust_mode == TailscaleTrustMode::SameUserAuto,
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.update_sharing_policy(
                                                    |c| {
                                                        c.trust_mode =
                                                            TailscaleTrustMode::SameUserAuto
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        pill_btn(
                                            "mesh-trust-plus",
                                            tr("remote.mesh.trustSameUserToken", cx),
                                            self.trust_mode
                                                == TailscaleTrustMode::SameUserPlusToken,
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.update_sharing_policy(
                                                    |c| {
                                                        c.trust_mode =
                                                            TailscaleTrustMode::SameUserPlusToken
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        pill_btn(
                                            "mesh-trust-tok",
                                            tr("remote.mesh.trustTokenOnly", cx),
                                            self.trust_mode == TailscaleTrustMode::TokenOnly,
                                            t,
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.update_sharing_policy(
                                                    |c| {
                                                        c.trust_mode = TailscaleTrustMode::TokenOnly
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            ),
                    ),
            )
            .when(peers.is_empty(), |this| {
                this.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.bg_2)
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
}
