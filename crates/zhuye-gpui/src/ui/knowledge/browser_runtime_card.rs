//! 扩展中心「内嵌浏览器运行时（CEF OSR）」独立安装管理卡片与多路镜像/离线导入交互。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{self, CefRuntimeStatus};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, BrowserStoreHandle};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::knowledge::plugins_tab::UnitPluginCb;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, tr, tr_vars};

/// 浏览器运行时卡片交互回调表。
pub(crate) struct BrowserRuntimeCardHandlers {
    pub on_install_online: UnitPluginCb,
    pub on_import_offline: UnitPluginCb,
    pub on_uninstall: UnitPluginCb,
}

/// 渲染扩展中心「内嵌浏览器引擎扩展」专属卡片（支持加速镜像、断点进度、离线 `.tar.xz` 导入与卸载）。
pub(crate) fn render_browser_runtime_card(
    status: &CefRuntimeStatus,
    mirror_input: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &App,
    h: BrowserRuntimeCardHandlers,
) -> AnyElement {
    let installing = status.install_progress_pct;
    let is_error = installing.is_none()
        && status
            .message
            .as_deref()
            .is_some_and(|m| m.contains("失败") || m.to_ascii_lowercase().contains("fail"));

    let status_badge = if status.installed && status.cef_osr_enabled {
        badge_pill(
            tr("marketplace.browserStatusReadyOsr", cx),
            t.ok_bg,
            t.ok,
            t,
        )
    } else if status.installed {
        badge_pill(
            tr("marketplace.browserStatusFallback", cx),
            t.warn_bg,
            t.warn,
            t,
        )
    } else {
        badge_pill(
            tr("marketplace.browserStatusNotInstalled", cx),
            t.surface_2,
            t.fg_4,
            t,
        )
    };

    let progress_line = match (
        installing,
        status.active_mirror.as_deref(),
        status.speed_kbps,
    ) {
        (Some(pct), Some(mirror), Some(spd)) if spd > 0 => Some(tr_vars(
            "browser.cefInstallingDetail",
            &[
                ("pct", pct.to_string()),
                ("mirror", mirror.to_string()),
                ("speed", spd.to_string()),
            ],
            cx,
        )),
        (Some(pct), _, _) => Some(tr_vars(
            "browser.cefInstalling",
            &[("pct", pct.to_string())],
            cx,
        )),
        _ => status.message.clone(),
    };

    div()
        .id("mkt-browser-runtime-card")
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(if is_error { t.danger } else { t.line })
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("marketplace.browserExtTitle", cx)),
                                )
                                .child(status_badge),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("marketplace.browserExtDesc", cx)),
                        ),
                )
                .child(div().flex().items_center().gap(px(6.0)).when(
                    installing.is_none(),
                    |row| {
                        row.child(
                            pill_btn(
                                "br-ext-install",
                                if is_error {
                                    tr("browser.retryInstall", cx)
                                } else {
                                    tr("marketplace.browserInstallOnline", cx)
                                },
                                !status.installed,
                                t,
                            )
                            .on_click({
                                let cb = h.on_install_online.clone();
                                move |_, w, cx| cb(w, cx)
                            }),
                        )
                        .child(
                            pill_btn(
                                "br-ext-offline",
                                tr("marketplace.browserImportArchive", cx),
                                false,
                                t,
                            )
                            .on_click({
                                let cb = h.on_import_offline.clone();
                                move |_, w, cx| cb(w, cx)
                            }),
                        )
                        .when(status.installed, |r| {
                            r.child(
                                danger_btn(
                                    "br-ext-uninstall",
                                    tr("marketplace.browserUninstall", cx),
                                    t,
                                )
                                .on_click({
                                    let cb = h.on_uninstall.clone();
                                    move |_, w, cx| cb(w, cx)
                                }),
                            )
                        })
                    },
                )),
        )
        .when_some(progress_line, |el, msg| {
            el.child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if is_error { t.danger_bg } else { t.bg_2 })
                    .text_size(px(t.fs_xs))
                    .text_color(if is_error { t.danger } else { t.fg_2 })
                    .child(msg),
            )
        })
        .when(status.runtime_dir.is_some(), |el| {
            let dir_str = status
                .runtime_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            el.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(format!("v{} · {}", status.version, dir_str)),
            )
        })
        .child(div().w_full().child(Input::new(mirror_input)))
        .into_any_element()
}

impl MarketplacePageView {
    /// 一键从 GitHub Releases（自动多路国内加速代理 failover + SHA-256 校验）安装 CEF 运行时。
    pub(super) fn install_browser_runtime(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw_mirror = self
            .browser_mirror_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let mirror = (!raw_mirror.is_empty()).then_some(raw_mirror);
        self.error = None;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let r = browser::install_cef_runtime(&agent, mirror.as_deref())
                        .await
                        .map(|_| ());
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_browser_runtime_op(weak, res, "marketplace.browserInstalledToast", cx);
        })
        .detach();
    }

    /// 弹出系统文件选择框，从本地离线 `.tar.xz`/`.tar.gz` 安装浏览器运行时扩展。
    pub(super) fn import_browser_runtime_archive(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let task = pick_files(false, tr("browser.selectOfflineArchive", cx), cx);
        cx.spawn(async move |weak, cx| {
            let files = task.await;
            let Some(path) = files.into_iter().next() else {
                return;
            };
            let res = host
                .spawn_agent(move |agent| async move {
                    let r = browser::install_cef_runtime_from_archive(&agent, &path)
                        .await
                        .map(|_| ());
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_browser_runtime_op(weak, res, "marketplace.browserInstalledToast", cx);
        })
        .detach();
    }

    /// 卸载 `$ZHUYE_HOME/runtimes/cef/` 下的已安装浏览器扩展包。
    pub(super) fn uninstall_browser_runtime(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let r = browser::uninstall_cef_runtime(&agent).await;
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_browser_runtime_op(weak, res, "marketplace.browserUninstalledToast", cx);
        })
        .detach();
    }

    fn finish_browser_runtime_op<E: std::fmt::Display>(
        weak: gpui_kit::WeakEntity<Self>,
        res: Result<(Result<(), String>, browser::BrowserWorkbenchSnapshot), E>,
        ok_toast_key: &'static str,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        let _ = weak.update(cx, |this, cx| {
            match res {
                Ok((Ok(()), wb)) => {
                    this.cef_runtime = wb.cef_runtime.clone();
                    this.error = None;
                    if let Some(h) = cx.try_global::<BrowserStoreHandle>().cloned() {
                        h.0.update(cx, |store, cx| store.ingest_snapshot(wb, cx));
                    }
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        let msg = tr(ok_toast_key, cx);
                        h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
                    }
                }
                Ok((Err(e), wb)) => {
                    this.cef_runtime = wb.cef_runtime.clone();
                    this.error = Some(e);
                    if let Some(h) = cx.try_global::<BrowserStoreHandle>().cloned() {
                        h.0.update(cx, |store, cx| store.ingest_snapshot(wb, cx));
                    }
                }
                Err(e) => this.error = Some(e.to_string()),
            }
            cx.notify();
        });
    }
}
