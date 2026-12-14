//! `code-search` 持久化代码索引检索插件卡片（Extension Center）与安装/绑定控制动作。

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use zhuye_desktop_host::services::plugins::{
    CodeSearchStatusSnapshot, bind_coidx_bin_dir, code_search_status, install_code_search_plugin,
};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

use crate::ui::knowledge::marketplace_page::{MarketplacePageView, MarketplaceTab};

/// 卡片无参动作回调签名。
pub(in crate::ui::knowledge) type CodeSearchAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// `code-search` 卡片动作回调集合。
#[derive(Clone)]
pub(in crate::ui::knowledge) struct CodeSearchCardHandlers {
    pub(in crate::ui::knowledge) on_install: CodeSearchAction,
    pub(in crate::ui::knowledge) on_bind_coidx: CodeSearchAction,
    pub(in crate::ui::knowledge) on_configure: CodeSearchAction,
    pub(in crate::ui::knowledge) on_open_chat: CodeSearchAction,
}

fn render_install_badge(status: &CodeSearchStatusSnapshot, t: &ZhuyeTheme, cx: &App) -> AnyElement {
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
        badge_pill(tr("marketplace.csNotInstalled", cx), t.surface_2, t.fg_4, t)
    }
}

fn render_mode_badge(status: &CodeSearchStatusSnapshot, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    match status.effective_mode.as_str() {
        "remote" => badge_pill(tr("marketplace.csModeRemote", cx), t.ok_bg, t.ok, t),
        "local" => badge_pill(tr("marketplace.csModeLocal", cx), t.ok_bg, t.ok, t),
        _ => badge_pill(tr("marketplace.csModeDegraded", cx), t.warn_bg, t.warn, t),
    }
}

fn render_shim_badge(status: &CodeSearchStatusSnapshot, t: &ZhuyeTheme, cx: &App) -> AnyElement {
    if status.shim_ready {
        let label = match status.shim_mode.as_deref() {
            Some("binary") => tr("marketplace.csShimBinary", cx),
            _ => tr("marketplace.csShimDesktopCli", cx),
        };
        badge_pill(label, t.surface_2, t.fg_2, t)
    } else if status.source_build_available {
        badge_pill(
            tr("marketplace.csShimSourceBuild", cx),
            t.surface_2,
            t.fg_3,
            t,
        )
    } else {
        badge_pill(tr("marketplace.csShimMissing", cx), t.warn_bg, t.warn, t)
    }
}

/// 渲染扩展中心内的 `code-search` 代码索引检索卡片。
pub(in crate::ui::knowledge) fn render_code_search_card(
    status: &CodeSearchStatusSnapshot,
    installing: bool,
    t: &ZhuyeTheme,
    cx: &App,
    handlers: CodeSearchCardHandlers,
) -> AnyElement {
    let installed = status.installed_id.is_some();
    let is_ready = status.effective_mode != "degraded";
    let can_invoke = installed && status.enabled && is_ready;

    let install_label = if installing {
        tr("marketplace.csInstallingBtn", cx)
    } else if installed {
        tr("marketplace.csReinstallBtn", cx)
    } else {
        tr("marketplace.csInstallBtn", cx)
    };

    let on_install = handlers.on_install;
    let on_bind = handlers.on_bind_coidx;
    let on_cfg = handlers.on_configure;
    let on_open = handlers.on_open_chat;

    let summary_path = status
        .remote_url
        .as_ref()
        .map(|u| tr_vars("marketplace.csRemoteTarget", &[("url", u.as_str())], cx))
        .or_else(|| {
            status.coidx_mcp_path.as_ref().map(|p| {
                tr_vars(
                    "marketplace.csLocalTarget",
                    &[("bin", p.as_str()), ("idx", status.index_dir.as_str())],
                    cx,
                )
            })
        })
        .unwrap_or_else(|| {
            tr_vars(
                "marketplace.csIndexDirLabel",
                &[("dir", status.index_dir.as_str())],
                cx,
            )
        });

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("marketplace.csTitle", cx)),
                                )
                                .child(badge_pill(
                                    format!("v{}", status.version),
                                    t.surface_2,
                                    t.fg_3,
                                    t,
                                ))
                                .child(render_install_badge(status, t, cx))
                                .child(render_mode_badge(status, t, cx))
                                .child(render_shim_badge(status, t, cx)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("marketplace.csDesc", cx)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            pill_btn(
                                "cs-install-btn",
                                install_label,
                                !installed && !installing,
                                t,
                            )
                            .when(!installing, |b| {
                                b.on_click(move |_, w, cx| on_install(w, cx))
                            }),
                        )
                        .child(
                            pill_btn(
                                "cs-bind-coidx-btn",
                                tr("marketplace.csBindCoidxBtn", cx),
                                false,
                                t,
                            )
                            .when(!installing, |b| b.on_click(move |_, w, cx| on_bind(w, cx))),
                        )
                        .child(
                            pill_btn("cs-cfg-btn", tr("marketplace.csConfigBtn", cx), false, t)
                                .on_click(move |_, w, cx| on_cfg(w, cx)),
                        )
                        .when(can_invoke, |row| {
                            row.child(
                                pill_btn("cs-run-cmd-btn", "/code-search", true, t)
                                    .on_click(move |_, w, cx| on_open(w, cx)),
                            )
                        }),
                ),
        )
        .when(!status.status_message.is_empty(), |el| {
            let msg_bg = if is_ready { t.bg_2 } else { t.warn_bg };
            let msg_fg = if is_ready { t.fg_2 } else { t.warn };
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
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .child(summary_path),
                )
                .when_some(status.shim_path.as_ref(), |col, sp| {
                    col.child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(format!("MCP: {sp}")),
                    )
                }),
        )
        .into_any_element()
}

impl MarketplacePageView {
    /// 一键安装并自动启用 `code-search` 代码索引插件（优先独立二进制，回退桌面 CLI `--mcp-code-search`）。
    pub(in crate::ui::knowledge) fn install_code_search_ext(&mut self, cx: &mut Context<Self>) {
        if self.installing_code_search {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.installing_code_search = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let install_res = install_code_search_plugin(&agent, None, true).await;
                    let snap = code_search_status(&agent).await;
                    (install_res, snap)
                })
                .await;
            Self::finish_code_search_op(weak, res, "marketplace.csInstalledToast", cx);
        })
        .detach();
    }

    /// 弹出目录选择框，将本机 `coidx` 二进制所在目录绑定至 `code-search` 配置并热重载。
    pub(in crate::ui::knowledge) fn bind_code_search_coidx_dir(&mut self, cx: &mut Context<Self>) {
        if self.installing_code_search {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let prompt = tr("marketplace.csPickCoidxPrompt", cx);
        let picker = pick_directory(prompt, cx);
        cx.spawn(async move |weak, cx| {
            let Some(dir): Option<PathBuf> = picker.await else {
                return;
            };
            let _ = weak.update(cx, |this, cx| {
                this.installing_code_search = true;
                this.error = None;
                cx.notify();
            });
            let res = host
                .spawn_agent(move |agent| async move {
                    let bind_res = bind_coidx_bin_dir(&agent, &dir).await;
                    let snap = code_search_status(&agent).await;
                    (bind_res.map(|s| s.effective_mode), snap)
                })
                .await;
            Self::finish_code_search_op(weak, res, "marketplace.csBoundToast", cx);
        })
        .detach();
    }

    /// 切换到插件面板并展开 `code-search` 的用户配置表单（Mode / Remote HTTP URL / Token Env / Bin Dir）。
    pub(in crate::ui::knowledge) fn open_code_search_config(&mut self, cx: &mut Context<Self>) {
        let cfg_id = self
            .code_search
            .installed_id
            .clone()
            .unwrap_or_else(|| "code-search@inline".to_string());
        self.tab = MarketplaceTab::Plugins;
        self.expanded_plugin_cfg.insert(cfg_id);
        self.refresh(cx);
    }

    /// 跳转到聊天页并预填 `/code-search ` 命令。
    pub(in crate::ui::knowledge) fn open_code_search_chat(&mut self, cx: &mut Context<Self>) {
        NavController::open_chat_with_prefill("/code-search ", cx);
    }

    fn finish_code_search_op<T, E: std::fmt::Display>(
        weak: gpui_kit::WeakEntity<Self>,
        res: Result<
            (
                Result<T, zhuye_desktop_host::error::HostError>,
                CodeSearchStatusSnapshot,
            ),
            E,
        >,
        ok_toast_key: &'static str,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        let _ = weak.update(cx, |this, cx| {
            this.installing_code_search = false;
            match res {
                Ok((Ok(_), snap)) => {
                    this.code_search = snap;
                    this.error = None;
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        let msg = tr(ok_toast_key, cx);
                        h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
                    }
                    this.refresh(cx);
                }
                Ok((Err(e), snap)) => {
                    this.code_search = snap;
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
