//! Tailscale 同账户设备工作区浏览与一键打开原生 Dialog。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable as _, Icon, IconName, WindowExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    DiscoveredTailscalePeer, RemoteDirBrowseListing, TailscalePeerEndpoint,
};

use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{ToastDispatch, pill_btn, theme, tr, tr_vars};

/// Dialog 模态视图态：承载当前选中节点、共享目录列表与对端文件夹树状浏览。
pub(crate) struct TailscaleWorkspaceDialogState {
    _win: AnyWindowHandle,
    focus_handle: FocusHandle,
    endpoint: Option<TailscalePeerEndpoint>,
    peers: Vec<DiscoveredTailscalePeer>,
    tab_browse: bool,
    shared_paths: Vec<(String, String)>,
    listing: Option<RemoteDirBrowseListing>,
    path_in: Entity<InputState>,
    loading: bool,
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

    fn new(
        initial_endpoint: Option<TailscalePeerEndpoint>,
        win: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path_in = cx.new(|cx| InputState::new(window, cx).placeholder("/Users/..."));
        let mut st = Self {
            _win: win,
            focus_handle: cx.focus_handle(),
            endpoint: initial_endpoint,
            peers: Vec::new(),
            tab_browse: false,
            shared_paths: Vec::new(),
            listing: None,
            path_in,
            loading: true,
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
                        return (Vec::new(), Some(ep), browse_res);
                    }
                    let mesh = services::connect::discover_tailscale_mesh(&agent).await;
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
                    (mesh.peers, chosen, browse_res)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match joined {
                    Ok((peers, chosen, browse_res)) => {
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
                    Err(e) => {
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate_dir(&mut self, target: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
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
                            this.path_in.update(cx, |st, cx| st.set_value(cur, window, cx));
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
        let typed_path = path_in.read(cx).value().trim().to_string();
        let selected_dir = if !typed_path.is_empty() {
            Some(typed_path)
        } else {
            listing.as_ref().map(|l| l.current_dir.clone())
        };

        let st_cancel = return_focus.clone();
        let st_btn_cancel = return_focus.clone();
        let state_open = state.clone();
        let state_tab1 = state.clone();
        let state_tab2 = state.clone();
        let state_up = state.clone();
        let ep_for_open = ep.clone();
        let sel_for_open = selected_dir.clone();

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
                    .child(Icon::new(IconName::FolderOpen).size(px(16.0)).text_color(t.accent))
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
                    .when(peers.iter().filter(|p| p.service_reachable).count() > 1, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(peers.into_iter().filter(|p| p.service_reachable).enumerate().map(
                                    |(i, peer)| {
                                        let active = ep.as_ref().is_some_and(|e| e.node_id == peer.node_id);
                                        let st_sw = state.clone();
                                        let p_label = peer.host_name.clone();
                                        pill_btn(format!("ts-dlg-peer-{i}"), p_label, active, &t).on_click(
                                            move |_, window, cx| {
                                                let tok = cx
                                                    .try_global::<HostRuntime>()
                                                    .and_then(|h| h.agent.remote_config().auth_token);
                                                let next_ep = peer.to_endpoint(tok);
                                                st_sw.update(cx, |s, cx| {
                                                    s.endpoint = Some(next_ep);
                                                    s.navigate_dir(None, window, cx);
                                                });
                                            },
                                        )
                                    },
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.0))
                            .child(
                                pill_btn(
                                    "ts-dlg-tab-shared",
                                    tr("tailscale.dialog.sharedTab", cx),
                                    !tab_browse,
                                    &t,
                                )
                                .on_click(move |_, _, cx| {
                                    state_tab1.update(cx, |s, cx| {
                                        s.tab_browse = false;
                                        cx.notify();
                                    });
                                }),
                            )
                            .child(
                                pill_btn(
                                    "ts-dlg-tab-browse",
                                    tr("tailscale.dialog.browseTab", cx),
                                    tab_browse,
                                    &t,
                                )
                                .on_click(move |_, _, cx| {
                                    state_tab2.update(cx, |s, cx| {
                                        s.tab_browse = true;
                                        cx.notify();
                                    });
                                }),
                            ),
                    )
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
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .max_h(px(260.0))
                                .when(shared.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_3)
                                            .child(tr("remote.mesh.noSharedDirs", cx)),
                                    )
                                })
                                .children(shared.into_iter().enumerate().map(|(i, (lbl, path))| {
                                    let ep_c = ep.clone();
                                    let p_c = path.clone();
                                    pill_btn(
                                        format!("ts-dlg-shared-{i}"),
                                        format!("{lbl} · {path}"),
                                        false,
                                        &t,
                                    )
                                    .on_click(move |_, window, cx| {
                                        if let Some(ep) = ep_c.clone() {
                                            window.close_dialog(cx);
                                            NavController::open_tailscale_workspace_new_chat(
                                                ep,
                                                p_c.clone(),
                                                Some(true),
                                                cx,
                                            );
                                        }
                                    })
                                })),
                        )
                    })
                    .when(tab_browse, |d| {
                        let parent = listing.as_ref().and_then(|l| l.parent_dir.clone());
                        let dirs = listing.map(|l| l.dirs).unwrap_or_default();
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when_some(parent, |row, p| {
                                            row.child(pill_btn("ts-dlg-up", "..", false, &t).on_click(
                                                move |_, window, cx| {
                                                    state_up.update(cx, |s, cx| {
                                                        s.navigate_dir(Some(p.clone()), window, cx);
                                                    });
                                                },
                                            ))
                                        })
                                        .child(div().flex_1().child(Input::new(&path_in))),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .max_h(px(220.0))
                                        .children(dirs.into_iter().take(40).enumerate().map(
                                            |(i, entry)| {
                                                let st_nav = state_open.clone();
                                                let next = entry.path;
                                                pill_btn(
                                                    format!("ts-dlg-dir-{i}"),
                                                    entry.name,
                                                    false,
                                                    &t,
                                                )
                                                .on_click(move |_, window, cx| {
                                                    st_nav.update(cx, |s, cx| {
                                                        s.navigate_dir(
                                                            Some(next.clone()),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                })
                                            },
                                        )),
                                ),
                        )
                    }),
            )
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_end()
                    .child(
                        Button::new("ts-dlg-cancel")
                            .ghost()
                            .debug_selector(|| "ts-dlg-cancel".into())
                            .label(tr("tailscale.dialog.cancel", cx))
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                if let Some(h) = &st_btn_cancel {
                                    h.focus(window, cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("ts-dlg-open")
                            .primary()
                            .disabled(ep_for_open.is_none() || sel_for_open.is_none())
                            .debug_selector(|| "ts-dlg-open".into())
                            .label(tr("tailscale.dialog.openBtn", cx))
                            .on_click(move |_, window, cx| {
                                if let (Some(ep), Some(dir)) =
                                    (ep_for_open.clone(), sel_for_open.clone())
                                {
                                    window.close_dialog(cx);
                                    NavController::open_tailscale_workspace_new_chat(
                                        ep,
                                        dir,
                                        Some(true),
                                        cx,
                                    );
                                } else {
                                    let msg = tr("remote.mesh.noPeers", cx);
                                    ToastDispatch::warn(cx, msg);
                                }
                            }),
                    ),
            )
    });

    ret
}
