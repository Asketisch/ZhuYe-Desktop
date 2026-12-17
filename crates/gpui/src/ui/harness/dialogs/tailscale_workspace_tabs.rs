//! Tailscale 工作区浏览器 Dialog 的设备切换栏、共享目录与路径浏览分区视图渲染辅助。

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, Entity, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::connect::{
    DiscoveredTailscalePeer, RemoteDirBrowseListing, TailscalePeerEndpoint,
};

use super::tailscale_workspace_dialog::TailscaleWorkspaceDialogState;
use crate::app::HostRuntime;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::nav::NavController;
use crate::ui::primitives::{pill_btn, tr};

pub(super) fn render_peer_bar(
    state: &Entity<TailscaleWorkspaceDialogState>,
    peers: &[DiscoveredTailscalePeer],
    ep: Option<&TailscalePeerEndpoint>,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
        peers
            .iter()
            .filter(|p| p.service_reachable)
            .cloned()
            .enumerate()
            .map(|(i, peer)| {
                let active = ep.is_some_and(|e| e.node_id == peer.node_id);
                let st_sw = state.clone();
                pill_btn(
                    format!("ts-dlg-peer-{i}"),
                    peer.host_name.clone(),
                    active,
                    t,
                )
                .on_click(move |_, window, cx| {
                    let tok = cx
                        .try_global::<HostRuntime>()
                        .and_then(|h| h.agent.remote_config().auth_token);
                    let next_ep = peer.to_endpoint(tok);
                    st_sw.update(cx, |s, cx| {
                        s.endpoint = Some(next_ep);
                        s.navigate_dir(None, window, cx);
                    });
                })
            }),
    )
}

pub(super) fn render_shared_tab(
    shared: Vec<(String, String)>,
    ep: Option<TailscalePeerEndpoint>,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Div {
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
            pill_btn(
                format!("ts-dlg-shared-{i}"),
                format!("{lbl} · {path}"),
                false,
                t,
            )
            .on_click(move |_, window, cx| {
                if let Some(ep) = ep_c.clone() {
                    window.close_dialog(cx);
                    NavController::open_tailscale_workspace_new_chat(
                        ep,
                        path.clone(),
                        Some(true),
                        cx,
                    );
                }
            })
        }))
}

pub(super) fn render_browse_tab(
    state: &Entity<TailscaleWorkspaceDialogState>,
    path_in: &Entity<InputState>,
    listing: Option<RemoteDirBrowseListing>,
    t: &ZhuyeTheme,
) -> gpui_kit::Div {
    let parent = listing.as_ref().and_then(|l| l.parent_dir.clone());
    let dirs = listing.map(|l| l.dirs).unwrap_or_default();
    let st_up = state.clone();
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
                    row.child(pill_btn("ts-dlg-up", "..", false, t).on_click(
                        move |_, window, cx| {
                            st_up.update(cx, |s, cx| s.navigate_dir(Some(p.clone()), window, cx));
                        },
                    ))
                })
                .child(div().flex_1().child(Input::new(path_in))),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .max_h(px(220.0))
                .children(dirs.into_iter().take(40).enumerate().map(|(i, entry)| {
                    let st_nav = state.clone();
                    let next = entry.path;
                    pill_btn(format!("ts-dlg-dir-{i}"), entry.name, false, t).on_click(
                        move |_, window, cx| {
                            st_nav
                                .update(cx, |s, cx| s.navigate_dir(Some(next.clone()), window, cx));
                        },
                    )
                })),
        )
}
