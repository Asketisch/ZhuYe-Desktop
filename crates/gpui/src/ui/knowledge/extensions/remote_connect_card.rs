//! `remote-connect` 可选远程协同扩展卡片（Extension Center）与下载/本地安装/启停动作。

use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::services::plugins::{
    PluginScope, RemoteConnectStatusSnapshot, download_and_install_remote_connect,
    install_remote_connect_local, remote_connect_status, toggle_plugin, uninstall_plugin,
};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::marketplace_page::{MarketplacePageView, MarketplaceTab};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr, tr_vars};

/// 卡片无参动作回调签名。
pub(in crate::ui::knowledge) type RemoteConnectAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// `remote-connect` 扩展卡片动作回调集合。
#[derive(Clone)]
pub(in crate::ui::knowledge) struct RemoteConnectCardHandlers {
    pub(in crate::ui::knowledge) on_install_release: RemoteConnectAction,
    pub(in crate::ui::knowledge) on_install_local: RemoteConnectAction,
    pub(in crate::ui::knowledge) on_toggle_enable: RemoteConnectAction,
    pub(in crate::ui::knowledge) on_configure: RemoteConnectAction,
    pub(in crate::ui::knowledge) on_open_panel: RemoteConnectAction,
    pub(in crate::ui::knowledge) on_uninstall: RemoteConnectAction,
}

fn render_install_badge(
    status: &RemoteConnectStatusSnapshot,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    if let Some(ver) = status.installed_version.as_deref() {
        let label = if status.enabled {
            tr_vars("marketplace.csInstalledEnabled", &[("ver", ver)], cx)
        } else {
            tr_vars("marketplace.csInstalledDisabled", &[("ver", ver)], cx)
        };
        let (bg, fg) = if status.enabled {
            (t.ok_bg, t.ok)
        } else {
            (t.warn_bg, t.warn)
        };
        badge_pill(label, bg, fg, t)
    } else {
        badge_pill(tr("marketplace.rcNotInstalled", cx), t.surface_2, t.fg_4, t)
    }
}

fn render_sidecar_badge(
    status: &RemoteConnectStatusSnapshot,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    if status.sidecar_running {
        let label = match status.status_port {
            Some(p) => tr_vars("marketplace.rcSidecarPort", &[("port", p.to_string())], cx),
            None => tr("marketplace.rcSidecarRunning", cx),
        };
        badge_pill(label, t.ok_bg, t.ok, t)
    } else {
        badge_pill(
            tr("marketplace.rcSidecarStopped", cx),
            t.surface_2,
            t.fg_3,
            t,
        )
    }
}

/// 渲染扩展中心内的 `remote-connect` 独立扩展卡片。
pub(in crate::ui::knowledge) fn render_remote_connect_card(
    status: &RemoteConnectStatusSnapshot,
    installing: bool,
    t: &ZhuyeTheme,
    cx: &App,
    handlers: RemoteConnectCardHandlers,
) -> AnyElement {
    let installed = status.installed_id.is_some();
    let enabled = installed && status.enabled;
    let on_rel = handlers.on_install_release;
    let on_loc = handlers.on_install_local;
    let on_tog = handlers.on_toggle_enable;
    let on_cfg = handlers.on_configure;
    let on_open = handlers.on_open_panel;
    let on_rm = handlers.on_uninstall;

    let rel_label = if installing {
        tr("marketplace.rcInstallingBtn", cx)
    } else if installed {
        tr("marketplace.rcReinstallBtn", cx)
    } else {
        tr("marketplace.rcInstallReleaseBtn", cx)
    };

    div()
        .id("remote-connect-ext-card")
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(if enabled && status.sidecar_running {
            t.accent
        } else {
            t.line
        })
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .min_w(px(260.0))
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_md))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("marketplace.rcTitle", cx)),
                                )
                                .child(badge_pill(
                                    status.capabilities.clone(),
                                    t.surface_2,
                                    t.fg_3,
                                    t,
                                ))
                                .child(render_install_badge(status, t, cx))
                                .when(enabled, |row| {
                                    row.child(render_sidecar_badge(status, t, cx))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("marketplace.rcDesc", cx)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .when(status.platform_supported, |row| {
                            row.child(
                                pill_btn("ext-rc-install-release", rel_label, !installed, t)
                                    .when(!installing, |b| {
                                        b.on_click(move |_, w, cx| on_rel(w, cx))
                                    }),
                            )
                        })
                        .when(status.source_build_available, |row| {
                            let loc_cb = on_loc.clone();
                            row.child(
                                pill_btn(
                                    "ext-rc-install-local",
                                    tr("marketplace.rcInstallLocalBtn", cx),
                                    false,
                                    t,
                                )
                                .when(!installing, |b| b.on_click(move |_, w, cx| loc_cb(w, cx))),
                            )
                        })
                        .when(installed, |row| {
                            row.child(
                                pill_btn(
                                    "ext-rc-toggle-btn",
                                    if status.enabled {
                                        tr("marketplace.rcDisableBtn", cx)
                                    } else {
                                        tr("marketplace.rcEnableBtn", cx)
                                    },
                                    !status.enabled,
                                    t,
                                )
                                .on_click(move |_, w, cx| on_tog(w, cx)),
                            )
                            .child(
                                pill_btn(
                                    "ext-rc-cfg-btn",
                                    tr("marketplace.csConfigBtn", cx),
                                    false,
                                    t,
                                )
                                .on_click(move |_, w, cx| on_cfg(w, cx)),
                            )
                        })
                        .when(enabled, |row| {
                            row.child(
                                pill_btn(
                                    "ext-rc-open-panel",
                                    tr("marketplace.rcOpenPanelBtn", cx),
                                    true,
                                    t,
                                )
                                .on_click(move |_, w, cx| on_open(w, cx)),
                            )
                        })
                        .when(installed, |row| {
                            row.child(
                                danger_btn(
                                    "ext-rc-uninstall",
                                    tr("marketplace.rcUninstallBtn", cx),
                                    t,
                                )
                                .on_click(move |_, w, cx| on_rm(w, cx)),
                            )
                        }),
                ),
        )
        .when(!status.status_message.is_empty(), |el| {
            let msg_bg = if enabled && status.sidecar_running {
                t.bg_2
            } else {
                t.surface_2
            };
            let msg_fg = if enabled { t.fg_2 } else { t.fg_3 };
            el.child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_SM))
                    .bg(msg_bg)
                    .text_size(px(t.fs_xs))
                    .text_color(msg_fg)
                    .child(status.status_message.clone()),
            )
        })
        .when_some(status.sidecar_bin_path.as_ref(), |el, bp| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(badge_pill("Sidecar", t.surface_2, t.fg_3, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .truncate()
                            .child(bp.clone()),
                    ),
            )
        })
        .into_any_element()
}

impl MarketplacePageView {
    /// 通过 GitHub Release（`gh-proxy.com` 镜像加速 + SHA-256）下载安装并启用 `remote-connect`。
    pub(in crate::ui::knowledge) fn install_remote_connect_release(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.installing_remote_connect {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.installing_remote_connect = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(move |agent| async move {
                    let install_res = download_and_install_remote_connect(
                        &agent,
                        None,
                        None,
                        None,
                        None,
                        true,
                        Some(accel),
                        None,
                    )
                    .await;
                    let snap = remote_connect_status(&agent).await;
                    (install_res, snap)
                })
                .await;
            Self::finish_remote_connect_op(weak, res, "marketplace.rcInstalledToast", cx);
        })
        .detach();
    }

    /// 从本地已有构建产物或源码直接安装并启用 `remote-connect` 扩展。
    pub(in crate::ui::knowledge) fn install_remote_connect_local_ext(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.installing_remote_connect {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.installing_remote_connect = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let install_res = install_remote_connect_local(&agent, None, true).await;
                    let snap = remote_connect_status(&agent).await;
                    (install_res, snap)
                })
                .await;
            Self::finish_remote_connect_op(weak, res, "marketplace.rcInstalledToast", cx);
        })
        .detach();
    }

    /// 切换已安装 `remote-connect` 扩展的启用/停用状态并实时同步 Sidecar。
    pub(in crate::ui::knowledge) fn toggle_remote_connect_ext(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.remote_connect.installed_id.clone() else {
            return;
        };
        let next = !self.remote_connect.enabled;
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(move |agent| async move {
                    let r = toggle_plugin(&agent, id, next).await;
                    let snap = remote_connect_status(&agent).await;
                    (r, snap)
                })
                .await;
            Self::finish_remote_connect_op(weak, res, "marketplace.rcToggledToast", cx);
        })
        .detach();
    }

    /// 卸载 `remote-connect` 扩展并停止 Sidecar。
    pub(in crate::ui::knowledge) fn uninstall_remote_connect_ext(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.remote_connect.installed_id.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(move |agent| async move {
                    let r = uninstall_plugin(&agent, &id, PluginScope::User).await;
                    let snap = remote_connect_status(&agent).await;
                    (r, snap)
                })
                .await;
            Self::finish_remote_connect_op(weak, res, "marketplace.rcUninstalledToast", cx);
        })
        .detach();
    }

    pub(in crate::ui::knowledge) fn open_remote_connect_config(&mut self, cx: &mut Context<Self>) {
        let cfg_id = self
            .remote_connect
            .installed_id
            .clone()
            .unwrap_or_else(|| "remote-connect@inline".to_string());
        self.tab = MarketplaceTab::Plugins;
        self.expanded_plugin_cfg.insert(cfg_id);
        self.refresh(cx);
    }

    pub(in crate::ui::knowledge) fn open_remote_connect_panel(&mut self, cx: &mut Context<Self>) {
        NavController::navigate(NavRoute::Remote, cx);
    }

    fn finish_remote_connect_op<T, E: std::fmt::Display>(
        weak: gpui_kit::WeakEntity<Self>,
        res: Result<
            (
                Result<T, zhuye_desktop_host::error::HostError>,
                RemoteConnectStatusSnapshot,
            ),
            E,
        >,
        ok_toast_key: &'static str,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        let _ = weak.update(cx, |this, cx| {
            this.installing_remote_connect = false;
            match res {
                Ok((Ok(_), snap)) => {
                    this.remote_connect = snap;
                    this.error = None;
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        let msg = tr(ok_toast_key, cx);
                        h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
                    }
                    this.refresh(cx);
                }
                Ok((Err(e), snap)) => {
                    this.remote_connect = snap;
                    this.error = Some(e.msg);
                }
                Err(e) => {
                    this.error = Some(e.to_string());
                }
            }
            cx.notify();
        });
    }
}
