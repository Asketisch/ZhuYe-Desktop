//! Tailscale 同账户设备工作区浏览与一键打开原生 Dialog。

use gpui_kit::component::input::InputState;
use gpui_kit::component::{Icon, IconName, WindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    ParentElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    DiscoveredTailscalePeer, RemoteDirBrowseListing, TailscalePeerEndpoint,
};

use super::tailscale_workspace_tabs::{
    render_browse_tab, render_dialog_footer, render_manual_probe_bar, render_peer_bar,
    render_shared_tab, render_tab_switcher,
};
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{theme, tr, tr_vars};

/// Dialog 模态视图态：承载当前选中节点、共享目录列表与对端文件夹树状浏览。
pub(crate) struct TailscaleWorkspaceDialogState {
    _win: AnyWindowHandle,
    focus_handle: FocusHandle,
    pub(super) endpoint: Option<TailscalePeerEndpoint>,
    peers: Vec<DiscoveredTailscalePeer>,
    pub(super) tab_browse: bool,
    shared_paths: Vec<(String, String)>,
    listing: Option<RemoteDirBrowseListing>,
    path_in: Entity<InputState>,
    manual_in: Entity<InputState>,
    loading: bool,
    probing_manual: bool,
    error: Option<String>,
}

impl Focusable for TailscaleWorkspaceDialogState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TailscaleWorkspaceDialogState {
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn is_ready(&self) -> bool {
        !self.loading && self.listing.is_some()
    }

    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn error_text(&self) -> Option<String> {
        self.error.clone()
    }

    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn current_path_text(&self, cx: &App) -> String {
        self.path_in.read(cx).value().to_string()
    }

    fn new(
        initial_endpoint: Option<TailscalePeerEndpoint>,
        win: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path_in = cx.new(|cx| InputState::new(window, cx).placeholder("/Users/..."));
        let manual_ph = tr("tailscale.dialog.manualPh", cx);
        let manual_in = cx.new(|cx| InputState::new(window, cx).placeholder(manual_ph));
        let mut st = Self {
            _win: win,
            focus_handle: cx.focus_handle(),
            endpoint: initial_endpoint,
            peers: Vec::new(),
            tab_browse: false,
            shared_paths: Vec::new(),
            listing: None,
            path_in,
            manual_in,
            loading: true,
            probing_manual: false,
            error: None,
        };
        st.reload(cx);
        st
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            self.loading = false;
            return;
        };
        self.loading = true;
        self.error = None;
        let ep_opt = self.endpoint.clone();
        cx.spawn(async move |weak, cx| {
            let joined = host
                .spawn_agent(|agent| async move {
                    if let Some(ep) = ep_opt {
                        let browse_res = Some(
                            services::connect::browse_tailscale_peer_dirs(&agent, &ep, None).await,
                        );
                        return Ok::<_, zhuye_desktop_host::error::HostError>((
                            Vec::new(),
                            Some(ep),
                            browse_res,
                        ));
                    }
                    let mesh = services::connect::discover_tailscale_mesh(&agent).await?;
                    let chosen = mesh
                        .peers
                        .iter()
                        .find(|p| p.service_reachable)
                        .map(|p| p.to_endpoint(agent.remote_config().auth_token));
                    let browse_res = match &chosen {
                        Some(ep) => Some(
                            services::connect::browse_tailscale_peer_dirs(&agent, ep, None).await,
                        ),
                        None => None,
                    };
                    Ok((mesh.peers, chosen, browse_res))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match joined {
                    Ok(Ok((peers, chosen, browse_res))) => {
                        this.peers = peers;
                        this.endpoint = chosen.clone();
                        if let Some(ep) = &chosen {
                            this.shared_paths = this
                                .peers
                                .iter()
                                .find(|p| p.node_id == ep.node_id)
                                .map(|p| {
                                    p.workspaces
                                        .iter()
                                        .map(|w| (w.label.clone(), w.path.clone()))
                                        .collect()
                                })
                                .unwrap_or_default();
                            if this.shared_paths.is_empty() {
                                this.tab_browse = true;
                            }
                        }
                        match browse_res {
                            Some(Ok(l)) => {
                                this.listing = Some(l);
                            }
                            Some(Err(e)) => {
                                this.error = Some(e.msg);
                            }
                            None => {}
                        }
                    }
                    Ok(Err(e)) => {
                        this.error = Some(e.msg);
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn navigate_dir(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ep) = self.endpoint.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.loading = true;
        self.error = None;
        cx.notify();
        let win_h = window.window_handle();
        cx.spawn(async move |weak, cx| {
            let joined = host
                .spawn_agent(|agent| async move {
                    services::connect::browse_tailscale_peer_dirs(&agent, &ep, target.as_deref())
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match joined {
                    Ok(Ok(l)) => {
                        let cur = l.current_dir.clone();
                        let _ = cx.update_window(win_h, |_, window, cx| {
                            this.path_in
                                .update(cx, |st, cx| st.set_value(cur, window, cx));
                        });
                        this.listing = Some(l);
                    }
                    Ok(Err(e)) => {
                        this.error = Some(e.msg);
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 手动输入 `IP[:port]` 直接探测并接入对端节点。
    pub(super) fn probe_manual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let target = self.manual_in.read(cx).value().trim().to_string();
        if target.is_empty() || self.probing_manual {
            return;
        }
        self.probing_manual = true;
        self.loading = true;
        self.error = None;
        cx.notify();
        let win_h = window.window_handle();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let peer =
                        services::connect::probe_manual_tailscale_peer(&agent, &target, None)
                            .await?;
                    let ep = peer.to_endpoint(agent.remote_config().auth_token);
                    let listing =
                        services::connect::browse_tailscale_peer_dirs(&agent, &ep, None).await;
                    Ok::<_, zhuye_desktop_host::error::HostError>((peer, ep, listing))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.probing_manual = false;
                this.loading = false;
                match res {
                    Ok(Ok((peer, ep, listing))) => {
                        this.shared_paths = peer
                            .workspaces
                            .iter()
                            .map(|w| (w.label.clone(), w.path.clone()))
                            .collect();
                        if let Some(slot) =
                            this.peers.iter_mut().find(|p| p.node_id == peer.node_id)
                        {
                            *slot = peer;
                        } else {
                            this.peers.push(peer);
                        }
                        this.endpoint = Some(ep);
                        if this.shared_paths.is_empty() {
                            this.tab_browse = true;
                        }
                        if let Ok(l) = listing {
                            let cur = l.current_dir.clone();
                            let _ = cx.update_window(win_h, |_, window, cx| {
                                this.path_in
                                    .update(cx, |st, cx| st.set_value(cur, window, cx));
                            });
                            this.listing = Some(l);
                        }
                    }
                    Ok(Err(e)) => {
                        this.error = Some(e.msg);
                    }
                    Err(e) => {
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// 打开 Tailscale 同账号设备工作区浏览器 Dialog（可预设具体设备，或自动挑选首台在线设备）。
pub(crate) fn open_tailscale_workspace_dialog(
    endpoint: impl Into<Option<TailscalePeerEndpoint>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TailscaleWorkspaceDialogState> {
    let return_focus = window.focused(cx);
    let win_handle = window.window_handle();
    let ep_opt = endpoint.into();
    let state = cx.new(|cx| TailscaleWorkspaceDialogState::new(ep_opt, win_handle, window, cx));
    let focused_once = std::cell::Cell::new(true);
    let ret = state.clone();

    window.open_dialog(cx, move |dialog, window, cx| {
        if focused_once.replace(false) {
            state.focus_handle(cx).focus(window, cx);
        }
        let t: ZhuyeTheme = theme(cx);
        let st = state.read(cx);
        let ep = st.endpoint.clone();
        let peers = st.peers.clone();
        let loading = st.loading;
        let error = st.error.clone();
        let tab_browse = st.tab_browse;
        let shared = st.shared_paths.clone();
        let listing = st.listing.clone();
        let path_in = st.path_in.clone();
        let manual_in = st.manual_in.clone();
        let probing_manual = st.probing_manual;
        let typed_path = path_in.read(cx).value().trim().to_string();
        // 无 path 的对端浏览仅返回共享工作区根清单（currentDir 为空），
        // 此时尚未选中可打开目录，必须由用户点选或输入路径后才允许打开。
        let selected_dir = if !typed_path.is_empty() {
            Some(typed_path)
        } else {
            listing
                .as_ref()
                .map(|l| l.current_dir.clone())
                .filter(|dir| !dir.trim().is_empty())
        };

        let st_cancel = return_focus.clone();
        let st_btn_cancel = return_focus.clone();
        let state_up = state.clone();
        let ep_for_open = ep.clone();
        let sel_for_open = selected_dir;

        let peer_label = ep
            .as_ref()
            .map(|e| e.display_name.as_str())
            .unwrap_or("Tailscale");
        let owner_label = ep
            .as_ref()
            .map(|e| e.owner_login.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("tailnet");

        dialog
            .centered()
            .width(px(620.0))
            .overlay_closable(false)
            .title(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .size(px(16.0))
                            .text_color(t.accent),
                    )
                    .child(tr("tailscale.dialog.title", cx)),
            )
            .on_cancel(move |_, window, cx| {
                if let Some(h) = &st_cancel {
                    h.focus(window, cx);
                }
                true
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr_vars(
                                "tailscale.dialog.subtitle",
                                &[("peer", peer_label), ("owner", owner_label)],
                                cx,
                            )),
                    )
                    .child(render_manual_probe_bar(
                        &state,
                        &manual_in,
                        probing_manual,
                        &t,
                        cx,
                    ))
                    .when(
                        peers.iter().filter(|p| p.service_reachable).count() > 1,
                        |d| d.child(render_peer_bar(&state, &peers, ep.as_ref(), &t)),
                    )
                    .child(render_tab_switcher(&state, tab_browse, &t, cx))
                    .when_some(error, |d, err| {
                        d.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.danger_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(err),
                        )
                    })
                    .when(loading, |d| {
                        d.child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("tailscale.dialog.loading", cx)),
                        )
                    })
                    .when(!tab_browse, |d| {
                        d.child(render_shared_tab(shared, ep.clone(), &t, cx))
                    })
                    .when(tab_browse, |d| {
                        d.child(render_browse_tab(&state_up, &path_in, listing, &t))
                    }),
            )
            .footer(render_dialog_footer(
                st_btn_cancel,
                ep_for_open,
                sel_for_open,
                cx,
            ))
    });

    ret
}
