//! 顶部窗口标题栏 —— macOS 左侧红绿灯避让 / Windows 右上角系统三键 + 侧栏/工作区/通知/终端/右栏/命令面板/配色开关。

use gpui_kit::component::IconName;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, WindowControlArea, div,
    prelude::FluentBuilder as _, px,
};

use crate::stores::{AgentStoreHandle, PreferencesStore, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{TITLEBAR_HEIGHT, TRAFFIC_LIGHT_GUTTER};
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::primitives::{badge_pill, icon_btn_tip, key_hint, theme, tr, with_tooltip};

/// 响应系统标题栏拖拽区双击：macOS 遵循系统双击偏好；Linux 与无头测试触发窗口缩放；
/// Windows 真实运行时由 `WindowControlArea::Drag`（`HTCAPTION`）走系统原生双击最大化/还原。
#[cfg(not(all(target_os = "windows", not(any(test, feature = "test-support")))))]
fn handle_titlebar_double_click(ev: &gpui_kit::MouseDownEvent, window: &mut Window) {
    if ev.click_count != 2 {
        return;
    }
    #[cfg(target_os = "macos")]
    window.titlebar_double_click();
    #[cfg(all(not(target_os = "macos"), not(any(test, feature = "test-support"))))]
    window.zoom_window();
    #[cfg(all(not(target_os = "macos"), any(test, feature = "test-support")))]
    window.titlebar_double_click();
}

/// 为拖拽区绑定非 Windows 平台（及测试期）的双击缩放监听。
fn attach_drag_double_click(
    el: gpui_kit::Stateful<gpui_kit::Div>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    #[cfg(all(target_os = "windows", not(any(test, feature = "test-support"))))]
    {
        el
    }
    #[cfg(not(all(target_os = "windows", not(any(test, feature = "test-support")))))]
    {
        el.on_mouse_down(gpui_kit::MouseButton::Left, |ev, window, _| {
            handle_titlebar_double_click(ev, window);
        })
    }
}

/// 顶部窗口标题条视图（消费全局 `ShellUiStore` 与 `AgentStore`）。
pub struct TitleBarView {
    last_ws_name: String,
    last_badge_count: usize,
    last_maximized: bool,
}

impl TitleBarView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<ThemeState>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            let maximized = window.is_maximized();
            if maximized != this.last_maximized {
                this.last_maximized = maximized;
                cx.notify();
            }
        })
        .detach();
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        }
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |this, _, cx| {
                let ws_name = Self::workspace_display_name(cx);
                let badge_count = Self::unread_badge_count(cx);
                if ws_name != this.last_ws_name || badge_count != this.last_badge_count {
                    this.last_ws_name = ws_name;
                    this.last_badge_count = badge_count;
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            last_ws_name: Self::workspace_display_name(cx),
            last_badge_count: Self::unread_badge_count(cx),
            last_maximized: window.is_maximized(),
        }
    }

    fn workspace_display_name(cx: &App) -> String {
        if cx.try_global::<crate::app::HostRuntime>().is_none() {
            return tr("app.title", cx);
        }
        crate::ui::workspace_tokens::active_workspace_label(cx, "composer.top.noWorkspace")
    }

    fn unread_badge_count(cx: &App) -> usize {
        let Some(handle) = cx.try_global::<AgentStoreHandle>() else {
            return 0;
        };
        let state = handle.0.read(cx).state();
        state.pending_interaction_count() + usize::from(state.last_error().is_some())
    }
}

impl Render for TitleBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));
        let settings_active =
            NavController::entity(cx).read(cx).route == NavRoute::Settings || shell.settings_open;

        let ws_name = Self::workspace_display_name(cx);
        let badge_count = Self::unread_badge_count(cx);
        let theme_pref = cx
            .try_global::<ThemeState>()
            .map(|s| s.preference)
            .unwrap_or(ThemePreference::System);
        let theme_icon = match theme_pref {
            ThemePreference::Light => IconName::Sun,
            ThemePreference::Dark => IconName::Moon,
            ThemePreference::System => IconName::Frame,
        };
        let monochrome_active = !shell.semantic;
        let fill_hover = t.fill;
        let show_window_controls = super::window_controls::should_render_window_controls(window);
        let gutter = if cfg!(target_os = "macos") {
            TRAFFIC_LIGHT_GUTTER
        } else {
            10.0
        };

        div()
            .id("zhuye-titlebar")
            .h(px(TITLEBAR_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(10.0))
            .pr(if show_window_controls {
                px(0.0)
            } else {
                px(10.0)
            })
            .bg(t.bg_2)
            .border_b_1()
            .border_color(t.line)
            .child(
                // 左簇：红绿灯避让区 + 侧栏折叠 + 当前工作区胶囊
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(attach_drag_double_click(
                        div()
                            .id("titlebar-gutter-drag")
                            .debug_selector(|| "titlebar-gutter-drag".into())
                            .w(px(gutter))
                            .h(px(TITLEBAR_HEIGHT))
                            .window_control_area(WindowControlArea::Drag),
                    ))
                    .child(
                        icon_btn_tip(
                            "titlebar-toggle-rail",
                            if shell.rail_open {
                                IconName::PanelLeftClose
                            } else {
                                IconName::PanelLeftOpen
                            },
                            shell.rail_open,
                            tr("harness.title.rail", cx),
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::toggle_rail(cx);
                        }),
                    )
                    .child(
                        div()
                            .id("titlebar-workspace-pill")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill_hover))
                            .on_click(|_, _, cx| {
                                NavController::start_new_chat(cx);
                            })
                            .child(
                                if crate::ui::workspace_tokens::is_active_workspace_remote(cx) {
                                    gpui_kit::component::Icon::new(
                                        gpui_kit::assets::IconName::Server,
                                    )
                                } else {
                                    gpui_kit::component::Icon::new(IconName::Folder)
                                }
                                .size(px(13.0))
                                .text_color(
                                    if crate::ui::workspace_tokens::is_active_workspace_remote(cx) {
                                        t.accent
                                    } else {
                                        t.fg_3
                                    },
                                ),
                            )
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg_2)
                                    .max_w(px(220.0))
                                    .overflow_hidden()
                                    .child(ws_name),
                            ),
                    ),
            )
            // 中间弹性拖拽区（保证系统标题栏随处可拖动，双击按系统习惯缩放/最大化窗口）
            .child(attach_drag_double_click(
                div()
                    .id("titlebar-center-drag")
                    .debug_selector(|| "titlebar-center-drag".into())
                    .flex_1()
                    .h(px(TITLEBAR_HEIGHT))
                    .window_control_area(WindowControlArea::Drag),
            ))
            // 右簇：通知收件箱、底部终端、右检查器、命令面板 ⌘K、单色开关、主题循环、设置 + Windows/Linux 系统三键
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                icon_btn_tip(
                                    "titlebar-inbox",
                                    IconName::Bell,
                                    shell.inbox_open,
                                    tr("harness.inbox.title", cx),
                                    &t,
                                )
                                .on_click(|_, _, cx| {
                                    ShellActions::toggle_inbox(cx);
                                }),
                            )
                            .when(badge_count > 0, |this| {
                                this.child(badge_pill(
                                    badge_count.to_string(),
                                    t.accent_bg,
                                    t.accent,
                                    &t,
                                ))
                            }),
                    )
                    .child(
                        icon_btn_tip(
                            "titlebar-terminal",
                            IconName::SquareTerminal,
                            shell.term_open,
                            tr("harness.title.term", cx),
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::toggle_term(cx);
                        }),
                    )
                    .child(
                        icon_btn_tip(
                            "titlebar-dock",
                            if shell.dock_open {
                                IconName::PanelRightClose
                            } else {
                                IconName::PanelRightOpen
                            },
                            shell.dock_open,
                            tr("harness.title.inspect", cx),
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::toggle_dock(cx);
                        }),
                    )
                    .child(with_tooltip(
                        div()
                            .id("titlebar-palette-trigger")
                            .debug_selector(|| "titlebar-palette-trigger".into())
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill_hover))
                            .on_click(|_, _, cx| {
                                ShellActions::toggle_palette(None, cx);
                            })
                            .child(
                                gpui_kit::component::Icon::new(IconName::Search)
                                    .size(px(13.0))
                                    .text_color(t.fg_3),
                            )
                            .child(key_hint(
                                if cfg!(target_os = "macos") {
                                    "⌘K"
                                } else {
                                    "Ctrl+K"
                                },
                                &t,
                            )),
                        tr("harness.title.palette", cx),
                    ))
                    .child(
                        icon_btn_tip(
                            "titlebar-monochrome",
                            IconName::Palette,
                            monochrome_active,
                            tr("harness.title.mono", cx),
                            &t,
                        )
                        .on_click(|_, window, cx| {
                            let semantic = ShellActions::toggle_semantic(cx);
                            let pref = cx
                                .try_global::<ThemeState>()
                                .map(|s| s.preference)
                                .unwrap_or(ThemePreference::System);
                            ThemeState::set_appearance(pref, semantic, Some(window), cx);
                        }),
                    )
                    .child(
                        icon_btn_tip(
                            "titlebar-theme",
                            theme_icon,
                            false,
                            tr("harness.title.theme", cx),
                            &t,
                        )
                        .on_click(|_, window, cx| {
                            let cur = cx
                                .try_global::<ThemeState>()
                                .map(|s| (s.preference, s.semantic))
                                .unwrap_or((ThemePreference::System, true));
                            let next = match cur.0 {
                                ThemePreference::System => ThemePreference::Dark,
                                ThemePreference::Dark => ThemePreference::Light,
                                ThemePreference::Light => ThemePreference::System,
                            };
                            ThemeState::set_appearance(next, cur.1, Some(window), cx);
                            if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                                prefs.update(|d| d.theme = next);
                            }
                        }),
                    )
                    .child(
                        icon_btn_tip(
                            "titlebar-settings",
                            IconName::Settings,
                            settings_active,
                            tr("harness.title.settings", cx),
                            &t,
                        )
                        .on_click(|_, _, cx| NavController::navigate(NavRoute::Settings, cx)),
                    )
                    .when(show_window_controls, |row| {
                        row.child(
                            div()
                                .pl(px(4.0))
                                .h_full()
                                .child(super::window_controls::render_window_controls(window, &t)),
                        )
                    }),
            )
    }
}
