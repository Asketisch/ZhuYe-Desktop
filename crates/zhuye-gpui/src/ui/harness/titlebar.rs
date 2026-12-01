//! 顶部窗口标题栏 —— 预留 macOS 红绿灯留白 + 侧栏/工作区/通知/终端/右栏/命令面板/配色开关。

use gpui_kit::component::IconName;
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, WindowControlArea, div,
    prelude::FluentBuilder as _, px,
};

use crate::stores::{AgentStoreHandle, PreferencesStore, ShellUiHandle, ShellUiStore};
use crate::theme::tokens::{TITLEBAR_HEIGHT, TRAFFIC_LIGHT_GUTTER};
use crate::theme::{ThemePreference, ThemeState};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::primitives::{badge_pill, icon_btn, key_hint, theme, tr};

/// 顶部窗口标题条视图（消费全局 `ShellUiStore` 与 `AgentStore`）。
pub struct TitleBarView;

impl TitleBarView {
    pub fn new() -> Self {
        Self
    }

    fn workspace_display_name(cx: &App) -> String {
        if let Some(host) = cx.try_global::<crate::app::HostRuntime>() {
            let ws = host.agent.workspace();
            if let Some(name) = ws.file_name().and_then(|n| n.to_str())
                && !name.is_empty()
            {
                return name.to_string();
            }
            let raw = ws.display().to_string();
            if !raw.is_empty() {
                return raw;
            }
        }
        tr("app.title", cx)
    }

    fn unread_badge_count(cx: &App) -> usize {
        let Some(handle) = cx.try_global::<AgentStoreHandle>() else {
            return 0;
        };
        let state = &handle.0.read(cx).state;
        state.pending_approvals.len()
            + state.pending_questions.len()
            + state.pending_ask_user.len()
            + state.pending_elicitations.len()
            + usize::from(state.pending_plan.is_some())
            + usize::from(state.last_error.is_some())
    }
}

impl Default for TitleBarView {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for TitleBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let shell = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).clone())
            .unwrap_or_else(|| ShellUiStore::from_persisted(&Default::default()));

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
            .px(px(10.0))
            .bg(t.bg_2)
            .border_b_1()
            .border_color(t.line)
            .child(
                // 左簇：红绿灯避让区 + 侧栏折叠 + 当前工作区胶囊
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(gutter))
                            .h(px(TITLEBAR_HEIGHT))
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(
                        icon_btn(
                            "titlebar-toggle-rail",
                            if shell.rail_open {
                                IconName::PanelLeftClose
                            } else {
                                IconName::PanelLeftOpen
                            },
                            shell.rail_open,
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
                                NavController::go_home(cx);
                            })
                            .child(
                                gpui_kit::component::Icon::new(IconName::Folder)
                                    .size(px(13.0))
                                    .text_color(t.fg_3),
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
            // 中间弹性拖拽区（保证系统标题栏随处可拖动）
            .child(
                div()
                    .flex_1()
                    .h(px(TITLEBAR_HEIGHT))
                    .window_control_area(WindowControlArea::Drag),
            )
            // 右簇：通知收件箱、底部终端、右检查器、命令面板 ⌘K、单色开关、主题循环
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(
                                icon_btn("titlebar-inbox", IconName::Bell, shell.inbox_open, &t)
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
                        icon_btn(
                            "titlebar-terminal",
                            IconName::SquareTerminal,
                            shell.term_open,
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::toggle_term(cx);
                        }),
                    )
                    .child(
                        icon_btn(
                            "titlebar-dock",
                            if shell.dock_open {
                                IconName::PanelRightClose
                            } else {
                                IconName::PanelRightOpen
                            },
                            shell.dock_open,
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::toggle_dock(cx);
                        }),
                    )
                    .child(
                        div()
                            .id("titlebar-palette-trigger")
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
                            .child(key_hint("⌘K", &t)),
                    )
                    .child(
                        icon_btn(
                            "titlebar-monochrome",
                            IconName::Palette,
                            monochrome_active,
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
                    .child(icon_btn("titlebar-theme", theme_icon, false, &t).on_click(
                        |_, window, cx| {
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
                        },
                    )),
            )
    }
}
