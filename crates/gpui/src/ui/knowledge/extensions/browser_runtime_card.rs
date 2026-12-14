//! 扩展中心「内置浏览器引擎（CEF OSR）」只读就绪状态卡片。

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::browser::CefRuntimeStatus;

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, tr};

/// 渲染扩展中心「内置浏览器引擎」只读状态卡（内置随主包分发，无需在线下载或手动安装）。
pub(crate) fn render_browser_runtime_card(
    status: &CefRuntimeStatus,
    t: &ZhuyeTheme,
    cx: &App,
) -> AnyElement {
    let is_error = status.has_error;

    let status_badge = if status.bundled && status.installed && status.cef_osr_enabled {
        badge_pill(
            tr("marketplace.browserStatusBuiltInOsr", cx),
            t.ok_bg,
            t.ok,
            t,
        )
    } else if status.installed && status.cef_osr_enabled {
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
                ),
        )
        .when_some(status.message.clone(), |el, msg| {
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
        .into_any_element()
}
