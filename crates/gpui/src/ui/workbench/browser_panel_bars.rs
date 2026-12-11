//! 受控浏览器面板的多标签条、CEF 运行时按需升级条与受控下载栏。

use gpui_kit::component::IconName;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{
    BrowserEngineKind, BrowserWorkbenchSnapshot, TabLifecycleState,
};

use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, icon_btn_tip, pill_btn, tr, tr_vars};
use crate::widgets::browser::BrowserCanvasView;

/// 渲染顶部多标签页条（含激活页、停泊 `Parked` 状态标识、关闭与新建标签）。
pub(crate) fn render_tab_strip(
    browser: Entity<BrowserCanvasView>,
    wb: &BrowserWorkbenchSnapshot,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let active_id = wb.active_tab_id.as_ref();
    let engine_badge = match wb.engine_kind {
        BrowserEngineKind::CefOsr => badge_pill(tr("browser.engineCef", cx), t.ok_bg, t.ok, t),
        BrowserEngineKind::ExternalCdp => {
            badge_pill(tr("browser.engineCdp", cx), t.fill, t.fg_2, t)
        }
    };

    div()
        .id("br-tab-strip")
        .px(px(8.0))
        .py(px(4.0))
        .border_b_1()
        .border_color(t.line)
        .bg(t.bg_2)
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(engine_badge)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .overflow_hidden()
                .children(wb.tabs.iter().map(|tab| {
                    let is_active = active_id == Some(&tab.tab_id);
                    let is_parked = tab.lifecycle == TabLifecycleState::Parked;
                    let tid = tab.tab_id.clone();
                    let tid_close = tab.tab_id.clone();
                    let br_act = browser.clone();
                    let br_close = browser.clone();
                    let label = if !tab.title.is_empty() {
                        tab.title.clone()
                    } else if !tab.url.is_empty() {
                        tab.url.clone()
                    } else {
                        tab.tab_id.to_string()
                    };
                    let display = if is_parked {
                        format!("{} ({})", label, tr("browser.parkedTag", cx))
                    } else {
                        label
                    };
                    let tab_bg = if is_active { t.surface } else { t.surface_2 };
                    let tab_fg = if is_active { t.fg } else { t.fg_3 };
                    let tab_border = if is_active { t.accent_line } else { t.line };

                    div()
                        .id(SharedString::from(format!("br-tab-{}", tid.as_str())))
                        .max_w(px(170.0))
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(RADIUS_XS))
                        .bg(tab_bg)
                        .border_1()
                        .border_color(tab_border)
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            let id = tid.clone();
                            br_act.update(cx, |b, cx| b.activate_tab(id, cx));
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .text_size(px(t.fs_xs))
                                .text_color(tab_fg)
                                .child(display),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "br-tab-x-{}",
                                    tid_close.as_str()
                                )))
                                .px(px(2.0))
                                .rounded(px(RADIUS_XS))
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_4)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let id = tid_close.clone();
                                    br_close.update(cx, |b, cx| b.close_tab(id, cx));
                                })
                                .child("×"),
                        )
                })),
        )
        .child(
            icon_btn_tip(
                "br-new-tab",
                IconName::Plus,
                false,
                tr("browser.newTab", cx),
                t,
            )
            .on_click(move |_, _, cx| {
                browser.update(cx, |b, cx| b.open_new_tab(None, cx));
            }),
        )
        .into_any_element()
}

/// 判断 CEF 安装/运行状态消息是否表示失败或异常（用于驱动错误横幅与「重试安装」按钮）。
pub(crate) fn is_cef_status_error(msg: Option<&str>) -> bool {
    msg.is_some_and(|raw| {
        let lower = raw.to_ascii_lowercase();
        raw.contains("失败")
            || raw.contains("不可达")
            || raw.contains("错误")
            || raw.contains("不兼容")
            || lower.contains("fail")
            || lower.contains("error")
            || lower.contains("404")
    })
}

/// 当未安装 CEF 运行时且侧边引擎未就绪时渲染按需安装/进度提示条（支持多路镜像速率、重试、离线导入与收起）。
pub(crate) fn render_cef_banner(
    browser: Entity<BrowserCanvasView>,
    wb: &BrowserWorkbenchSnapshot,
    on_dismiss: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    if wb.cef_runtime.installed {
        return None;
    }
    let installing = wb.cef_runtime.install_progress_pct;
    let is_error = installing.is_none() && is_cef_status_error(wb.cef_runtime.message.as_deref());

    let status_text = match (
        installing,
        wb.cef_runtime.active_mirror.as_deref(),
        wb.cef_runtime.speed_kbps,
    ) {
        (Some(pct), Some(mirror), Some(spd)) if spd > 0 => tr_vars(
            "browser.cefInstallingDetail",
            &[
                ("pct", pct.to_string()),
                ("mirror", mirror.to_string()),
                ("speed", spd.to_string()),
            ],
            cx,
        ),
        (Some(pct), _, _) => tr_vars("browser.cefInstalling", &[("pct", pct.to_string())], cx),
        _ => wb
            .cef_runtime
            .message
            .clone()
            .unwrap_or_else(|| tr("browser.cefOptionalHint", cx)),
    };

    let br_install = browser.clone();
    let br_import = browser;
    Some(
        div()
            .id("br-cef-banner")
            .px(px(10.0))
            .py(px(4.0))
            .border_b_1()
            .border_color(if is_error { t.danger } else { t.line })
            .bg(if is_error { t.danger_bg } else { t.surface_2 })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(t.fs_xs))
                    .text_color(if is_error { t.danger } else { t.fg_3 })
                    .child(status_text),
            )
            .when(installing.is_none(), |row| {
                row.child(
                    pill_btn(
                        "br-install-cef",
                        if is_error {
                            tr("browser.retryInstall", cx)
                        } else {
                            tr("browser.installCef", cx)
                        },
                        false,
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        br_install.update(cx, |b, cx| b.install_cef_runtime(cx));
                    }),
                )
                .child(
                    pill_btn("br-import-cef", tr("browser.importOffline", cx), false, t).on_click(
                        move |_, _, cx| {
                            br_import.update(cx, |b, cx| b.import_cef_archive(cx));
                        },
                    ),
                )
                .child(
                    div()
                        .id("br-cef-banner-dismiss")
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(RADIUS_XS))
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_4)
                        .cursor_pointer()
                        .on_click(move |_, w, cx| on_dismiss(w, cx))
                        .child("×"),
                )
            })
            .into_any_element(),
    )
}

/// 当存在受控下载记录时，渲染底部轻量下载记录栏。
pub(crate) fn render_downloads_bar(
    wb: &BrowserWorkbenchSnapshot,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    if wb.downloads.is_empty() {
        return None;
    }
    Some(
        div()
            .id("br-downloads-shelf")
            .px(px(10.0))
            .py(px(5.0))
            .border_t_1()
            .border_color(t.line)
            .bg(t.surface)
            .flex()
            .items_center()
            .gap(px(8.0))
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(t.fg_3)
                    .child(tr("browser.downloads", cx)),
            )
            .children(wb.downloads.iter().take(4).map(|dl| {
                let label = if let Some(total) = dl.total_bytes.filter(|&v| v > 0) {
                    let pct = ((dl.received_bytes * 100) / total).min(100);
                    format!("{} ({pct}%)", dl.filename)
                } else {
                    format!("{} [{}]", dl.filename, dl.state)
                };
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.fill)
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(label)
            }))
            .into_any_element(),
    )
}
