//! 受控浏览器面板的多标签条、CEF 运行时按需升级条与受控下载栏。

use gpui_kit::component::IconName;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::{
    BrowserEngineKind, BrowserWorkbenchSnapshot, TabLifecycleState,
};
use zhuye_desktop_host::services::preview::PortProbe;

use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, danger_btn, icon_btn_tip, pill_btn, tr};
use crate::widgets::browser::{BrowserCanvasView, BrowserDevicePreset};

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

/// 开发期未内置 CEF 运行时（`cargo run` 裸运行）或存在运行时诊断错误时，渲染可收起的降级提示条。
pub(crate) fn render_cef_banner(
    wb: &BrowserWorkbenchSnapshot,
    on_dismiss: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    if wb.cef_runtime.installed && !wb.cef_runtime.has_error {
        return None;
    }
    let is_error = wb.cef_runtime.has_error;
    let status_text = wb
        .cef_runtime
        .message
        .clone()
        .unwrap_or_else(|| tr("browser.cefOptionalHint", cx));

    Some(
        div()
            .id("br-cef-banner")
            .debug_selector(|| "br-cef-banner".into())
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

/// 渲染浏览器次级设备预设、端口扫描、引擎切换与租约控制栏。
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_secondary_toolbar(
    browser: Entity<BrowserCanvasView>,
    wb: &BrowserWorkbenchSnapshot,
    device: BrowserDevicePreset,
    scanning_ports: bool,
    running: bool,
    is_agent: bool,
    is_takeover: bool,
    on_scan_ports: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let br_desk = browser.clone();
    let br_tab = browser.clone();
    let br_mob = browser.clone();
    let br_eng = browser.clone();
    let br_dev = browser.clone();
    let br_take = browser.clone();
    let br_stop = browser.clone();
    let br_rel = browser;
    div()
        .w_full()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(4.0))
        .child(
            pill_btn(
                "br-dev-desktop",
                tr("browser.desk", cx),
                device == BrowserDevicePreset::Desktop,
                t,
            )
            .on_click(move |_, _, cx| {
                br_desk.update(cx, |b, cx| b.set_device(BrowserDevicePreset::Desktop, cx));
            }),
        )
        .child(
            pill_btn(
                "br-dev-tab",
                tr("browser.tab", cx),
                device == BrowserDevicePreset::Tablet,
                t,
            )
            .on_click(move |_, _, cx| {
                br_tab.update(cx, |b, cx| b.set_device(BrowserDevicePreset::Tablet, cx));
            }),
        )
        .child(
            pill_btn(
                "br-dev-mob",
                tr("browser.mob", cx),
                device == BrowserDevicePreset::Phone,
                t,
            )
            .on_click(move |_, _, cx| {
                br_mob.update(cx, |b, cx| b.set_device(BrowserDevicePreset::Phone, cx));
            }),
        )
        .child(
            pill_btn(
                "br-scan-ports",
                if scanning_ports {
                    tr("browser.portsBusy", cx)
                } else {
                    tr("browser.ports", cx)
                },
                false,
                t,
            )
            .on_click(move |_, w, cx| on_scan_ports(w, cx)),
        )
        .when(wb.cef_runtime.installed, |row| {
            let next_eng = if wb.engine_kind == BrowserEngineKind::CefOsr {
                BrowserEngineKind::ExternalCdp
            } else {
                BrowserEngineKind::CefOsr
            };
            row.child(
                pill_btn("br-switch-engine", tr("browser.switchEngine", cx), false, t).on_click(
                    move |_, _, cx| {
                        br_eng.update(cx, |b, cx| b.switch_preferred_engine(next_eng, cx));
                    },
                ),
            )
        })
        .when(running, |row| {
            row.child(
                pill_btn("br-devtools", tr("browser.devtools", cx), false, t).on_click(
                    move |_, _, cx| {
                        br_dev.update(cx, |b, cx| b.open_devtools(cx));
                    },
                ),
            )
        })
        .when(is_agent, |row| {
            row.child(
                pill_btn("br-takeover", tr("browser.takeOver", cx), true, t).on_click(
                    move |_, _, cx| {
                        br_take.update(cx, |b, cx| b.take_over(cx));
                    },
                ),
            )
            .child(
                danger_btn("br-stop-agent", tr("browser.stopAgent", cx), t).on_click(
                    move |_, _, cx| {
                        br_stop.update(cx, |b, cx| b.stop_agent(cx));
                    },
                ),
            )
        })
        .when(is_takeover, |row| {
            row.child(
                pill_btn("br-release", tr("browser.releaseControl", cx), true, t).on_click(
                    move |_, _, cx| {
                        br_rel.update(cx, |b, cx| b.release_takeover(cx));
                    },
                ),
            )
        })
        .into_any_element()
}

/// 渲染探测到的本地开放 Web 端口一键快捷跳转栏。
pub(crate) fn render_ports_bar(
    browser: Entity<BrowserCanvasView>,
    open_ports: Vec<PortProbe>,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    div()
        .px(px(10.0))
        .py(px(4.0))
        .border_b_1()
        .border_color(t.line)
        .bg(t.bg_2)
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .child(tr("browser.live", cx)),
        )
        .children(open_ports.into_iter().map(|p| {
            let url = p.url.clone();
            let br = browser.clone();
            div()
                .id(SharedString::from(format!("live-port-{}", p.port)))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(RADIUS_XS))
                .bg(t.ok_bg)
                .text_size(px(t.fs_xs))
                .text_color(t.ok)
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let u = url.clone();
                    br.update(cx, |b, cx| b.navigate(u, cx));
                })
                .child(format!(":{}", p.port))
        }))
        .into_any_element()
}
