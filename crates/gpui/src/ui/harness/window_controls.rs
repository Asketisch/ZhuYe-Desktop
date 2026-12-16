//! 非 macOS 平台标题栏右侧系统窗口控制按钮（最小化 / 最大化-还原 / 关闭）。
//!
//! 视觉与交互严格遵循平台习惯，区别于 macOS 左侧圆点红绿灯：
//! - macOS：由系统渲染左侧红绿灯，本模块返回不渲染；
//! - Windows：在标题栏右上角贴边渲染标准 Windows 线框三键，并交由 `WindowControlArea`
//!   原生接入 `WM_NCHITTEST`（含最小化、最大化/还原双向切换、关闭及 Win11 Snap Layouts）；
//! - Linux：仅在客户端装饰（`Decorations::Client`）模式下渲染并驱动窗口动作。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, Decorations, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, WindowControlArea, div,
    prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::named_debug_selector;

/// 单个窗口控制按钮逻辑宽度（贴合 Windows 11 Caption Button 比例）。
const CAPTION_BUTTON_WIDTH: f32 = 44.0;

#[cfg(all(test, feature = "test-support"))]
thread_local! {
    static FORCE_WINDOW_CONTROLS_FOR_TEST: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

/// 仅用于无头测试：显式覆写是否渲染右侧系统窗口控制按钮。
#[cfg(all(test, feature = "test-support"))]
pub(crate) fn set_window_controls_override_for_test(value: Option<bool>) {
    FORCE_WINDOW_CONTROLS_FOR_TEST.with(|cell| cell.set(value));
}

#[derive(Clone, Copy)]
enum WindowControlKind {
    Minimize,
    MaximizeOrRestore,
    Close,
}

impl WindowControlKind {
    const fn id(self) -> &'static str {
        match self {
            Self::Minimize => "titlebar-win-min",
            Self::MaximizeOrRestore => "titlebar-win-max",
            Self::Close => "titlebar-win-close",
        }
    }

    const fn control_area(self) -> WindowControlArea {
        match self {
            Self::Minimize => WindowControlArea::Min,
            Self::MaximizeOrRestore => WindowControlArea::Max,
            Self::Close => WindowControlArea::Close,
        }
    }

    const fn icon(self, is_maximized: bool) -> IconName {
        match self {
            Self::Minimize => IconName::WindowMinimize,
            Self::MaximizeOrRestore if is_maximized => IconName::WindowRestore,
            Self::MaximizeOrRestore => IconName::WindowMaximize,
            Self::Close => IconName::WindowClose,
        }
    }
}

/// 判断当前窗口是否应在标题栏最右侧渲染平台窗口控制按钮。
pub(crate) fn should_render_window_controls(window: &Window) -> bool {
    #[cfg(all(test, feature = "test-support"))]
    if let Some(forced) = FORCE_WINDOW_CONTROLS_FOR_TEST.with(|cell| cell.get()) {
        return forced;
    }
    if cfg!(target_os = "macos") || cfg!(target_family = "wasm") {
        return false;
    }
    if cfg!(target_os = "windows") {
        return true;
    }
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// 渲染标题栏右上角最小化 / 最大化(还原) / 关闭按钮组。
pub(crate) fn render_window_controls(window: &Window, t: &ZhuyeTheme) -> AnyElement {
    let caps = window.window_controls();
    let is_maximized = window.is_maximized();

    let group_id = gpui_kit::ElementId::Name("titlebar-window-controls".into());
    let mut row = div()
        .id(group_id.clone())
        .flex()
        .items_center()
        .h_full()
        .flex_shrink_0();
    row = named_debug_selector(row, &group_id);

    if caps.minimize {
        row = row.child(caption_button(WindowControlKind::Minimize, is_maximized, t));
    }
    if caps.maximize {
        row = row.child(caption_button(
            WindowControlKind::MaximizeOrRestore,
            is_maximized,
            t,
        ));
    }
    row.child(caption_button(WindowControlKind::Close, is_maximized, t))
        .into_any_element()
}

fn caption_button(kind: WindowControlKind, is_maximized: bool, t: &ZhuyeTheme) -> AnyElement {
    let is_close = matches!(kind, WindowControlKind::Close);
    let hover_bg = if is_close { t.diff_del_fg } else { t.fill };
    let active_bg = if is_close {
        t.diff_del_fg.opacity(0.85)
    } else {
        t.fill_2
    };
    let hover_fg = if is_close {
        if t.is_dark { t.white } else { t.on_white }
    } else {
        t.fg
    };
    let use_native_win_nc =
        cfg!(target_os = "windows") && !cfg!(any(test, feature = "test-support"));

    let id = gpui_kit::ElementId::Name(kind.id().into());
    let base = div()
        .id(id.clone())
        .flex()
        .items_center()
        .justify_center()
        .w(px(CAPTION_BUTTON_WIDTH))
        .h_full()
        .flex_shrink_0()
        .text_color(t.fg_2)
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .active(move |s| s.bg(active_bg).text_color(hover_fg))
        .window_control_area(kind.control_area())
        .when(!use_native_win_nc, |this| {
            // 非 Windows 原生非客户区路径（如 Linux CSD 与测试桩）由 GPUI 事件触发窗口控制。
            this.on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, _| match kind {
                WindowControlKind::Minimize => window.minimize_window(),
                WindowControlKind::MaximizeOrRestore => window.zoom_window(),
                WindowControlKind::Close => window.remove_window(),
            })
        })
        .child(Icon::new(kind.icon(is_maximized)).size(px(14.0)));

    named_debug_selector(base, &id).into_any_element()
}
