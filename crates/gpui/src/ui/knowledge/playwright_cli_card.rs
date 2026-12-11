//! 扩展中心「Playwright CLI（@playwright/cli + 官方 Skill + 多内核）」协同安装管理卡片。

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{self, PlaywrightCliStatus, PlaywrightInstallOptions};

use crate::app::HostRuntime;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, BrowserStoreHandle};
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::knowledge::plugins_tab::UnitPluginCb;
use crate::ui::primitives::{TargetUiCallback, badge_pill, danger_btn, pill_btn, tr, tr_vars};

/// Playwright CLI 管理卡片交互回调集合。
pub(crate) struct PlaywrightCliCardHandlers {
    pub on_install_cli: UnitPluginCb,
    pub on_install_browser: TargetUiCallback,
    pub on_uninstall: UnitPluginCb,
}

/// 渲染扩展中心 Playwright CLI 状态、Skill 同步状态与 Chromium/Firefox/WebKit 按需内核控制卡片。
pub(crate) fn render_playwright_cli_card(
    status: &PlaywrightCliStatus,
    t: &ZhuyeTheme,
    cx: &App,
    h: PlaywrightCliCardHandlers,
) -> AnyElement {
    let is_error = !status.busy
        && status
            .message
            .as_deref()
            .is_some_and(|m| m.contains("失败") || m.contains("过低") || m.contains("未检测"));

    let cli_badge = if status.cli_installed {
        let txt = match &status.cli_version {
            Some(ver) => tr_vars("marketplace.pwInstalledBadge", &[("ver", ver.as_str())], cx),
            None => tr("marketplace.pwInstalled", cx),
        };
        badge_pill(txt, t.ok_bg, t.ok, t)
    } else {
        badge_pill(tr("marketplace.pwNotInstalled", cx), t.surface_2, t.fg_4, t)
    };

    let skill_badge = if status.skill_installed {
        badge_pill(
            tr("marketplace.pwSkillReady", cx),
            t.accent_soft,
            t.accent,
            t,
        )
    } else {
        badge_pill(tr("marketplace.pwSkillMissing", cx), t.surface_2, t.fg_4, t)
    };

    let node_badge = if status.node_available {
        status.node_version.as_deref().map(|v| {
            badge_pill(
                tr_vars("marketplace.pwNodeReady", &[("ver", v)], cx),
                t.surface_2,
                t.fg_3,
                t,
            )
        })
    } else {
        Some(badge_pill(
            tr("marketplace.pwNodeMissing", cx),
            t.warn_bg,
            t.warn,
            t,
        ))
    };

    let managed_removable =
        status.cli_installed && status.install_source.as_deref() == Some("managed-runtime");
    let browser_cb = h.on_install_browser.clone();

    div()
        .id("mkt-playwright-cli-card")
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
                                .flex_wrap()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("marketplace.pwTitle", cx)),
                                )
                                .child(cli_badge)
                                .child(skill_badge)
                                .when_some(node_badge, |row, b| row.child(b)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("marketplace.pwDesc", cx)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .when(!status.busy, |row| {
                            row.child(
                                pill_btn(
                                    "pw-ext-install",
                                    if status.cli_installed {
                                        tr("marketplace.pwReinstallBtn", cx)
                                    } else {
                                        tr("marketplace.pwInstallBtn", cx)
                                    },
                                    !status.cli_installed,
                                    t,
                                )
                                .on_click({
                                    let cb = h.on_install_cli.clone();
                                    move |_, w, cx| cb(w, cx)
                                }),
                            )
                            .when(managed_removable, |r| {
                                r.child(
                                    danger_btn(
                                        "pw-ext-uninstall",
                                        tr("marketplace.pwUninstallBtn", cx),
                                        t,
                                    )
                                    .on_click({
                                        let cb = h.on_uninstall.clone();
                                        move |_, w, cx| cb(w, cx)
                                    }),
                                )
                            })
                        }),
                ),
        )
        .when(status.cli_installed && !status.busy, |el| {
            el.child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(["chromium", "firefox", "webkit"].into_iter().map(|engine| {
                        let ready = status.installed_browsers.iter().any(|b| b == engine);
                        let label = if ready {
                            tr_vars("marketplace.pwInstalledBrowser", &[("name", engine)], cx)
                        } else {
                            tr_vars("marketplace.pwInstallBrowser", &[("name", engine)], cx)
                        };
                        let eng_s = engine.to_string();
                        let cb = browser_cb.clone();
                        pill_btn(format!("pw-eng-{engine}"), label, ready, t)
                            .on_click(move |_, w, cx| cb(eng_s.clone(), w, cx))
                    }))
                    .when_some(status.cdp_attach_url.clone(), |row, url| {
                        row.child(badge_pill(
                            tr_vars("marketplace.pwCdpReady", &[("url", url.as_str())], cx),
                            t.ok_bg,
                            t.ok,
                            t,
                        ))
                    }),
            )
        })
        .when_some(
            status.message.clone().or_else(|| {
                status
                    .busy
                    .then(|| tr("marketplace.pwInstallingDetail", cx))
            }),
            |el, msg| {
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
            },
        )
        .when_some(status.cli_path.as_ref(), |el, p| {
            el.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(p.display().to_string()),
            )
        })
        .into_any_element()
}

impl MarketplacePageView {
    /// 一键同步安装 `@playwright/cli` 并激活 `$ZHUYE_HOME/skills/playwright-cli` 技能。
    pub(super) fn install_playwright_cli_ext(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw_mirror = self
            .browser_mirror_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let opts = PlaywrightInstallOptions {
            mirror_override: (!raw_mirror.is_empty()).then_some(raw_mirror),
            install_browser: None,
            sync_user_agents_skill: true,
        };
        self.pw_status.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let r = browser::install_playwright_cli(&agent, opts).await;
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_pw_op(weak, res, "marketplace.pwInstalledToast", cx);
        })
        .detach();
    }

    /// 按需下载指定 Playwright 浏览器内核（`chromium` / `firefox` / `webkit`）。
    pub(super) fn install_playwright_browser_ext(
        &mut self,
        engine: String,
        cx: &mut Context<Self>,
    ) {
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
        self.pw_status.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(move |agent| async move {
                    let r = browser::install_playwright_browser(&agent, &engine, mirror.as_deref())
                        .await;
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_pw_op(weak, res, "marketplace.pwBrowserInstalledToast", cx);
        })
        .detach();
    }

    /// 卸载托管 Playwright CLI 与同步技能。
    pub(super) fn uninstall_playwright_cli_ext(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.pw_status.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let r = browser::uninstall_playwright_cli(&agent).await;
                    let wb = browser::workbench_snapshot(&agent).await;
                    (r, wb)
                })
                .await;
            Self::finish_pw_op(weak, res, "marketplace.pwUninstalledToast", cx);
        })
        .detach();
    }

    fn finish_pw_op<E: std::fmt::Display>(
        weak: gpui_kit::WeakEntity<Self>,
        res: Result<
            (
                Result<PlaywrightCliStatus, String>,
                browser::BrowserWorkbenchSnapshot,
            ),
            E,
        >,
        ok_toast_key: &'static str,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        let _ = weak.update(cx, |this, cx| {
            this.pw_status.busy = false;
            match res {
                Ok((Ok(st), wb)) => {
                    this.pw_status = st;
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
                    this.pw_status = wb.playwright_cli.clone();
                    this.pw_status.busy = false;
                    this.pw_status.message = Some(e.clone());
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
