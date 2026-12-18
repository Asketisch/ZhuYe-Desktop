//! 全局工作台壳层状态更新辅助入口（自动同步 `ShellUiStore` 与 `PreferencesStore`）。

use gpui_kit::App;

use crate::stores::{DockTabKind, InspectorTab, PreferencesStore, ShellUiHandle, ShellUiStore};

/// 全局工作台壳层状态更新辅助函数（自动传入并同步 `PreferencesStore`）。
pub struct ShellActions;

impl ShellActions {
    pub fn update_with_prefs(
        cx: &mut App,
        f: impl FnOnce(
            &mut ShellUiStore,
            Option<&PreferencesStore>,
            &mut gpui_kit::Context<ShellUiStore>,
        ),
    ) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let prefs = cx.try_global::<PreferencesStore>().cloned();
        handle.0.update(cx, |s, cx| {
            f(s, prefs.as_ref(), cx);
        });
    }

    pub fn toggle_rail(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_rail(p, cx);
            } else {
                s.rail_open = !s.rail_open;
                cx.notify();
            }
        });
    }

    pub fn toggle_dock(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            let next_open = !s.dock_open;
            if next_open && s.open_tabs.is_empty() {
                if let Some(p) = prefs {
                    s.open_dock_tab(DockTabKind::NewTab, None, None, p, cx);
                } else {
                    let fallback = PreferencesStore::load_from(None);
                    s.open_dock_tab(DockTabKind::NewTab, None, None, &fallback, cx);
                }
                return;
            }
            s.dock_open = next_open;
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.dock_open = s.dock_open);
            }
            cx.notify();
        });
    }

    pub fn toggle_term(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_term(p, cx);
            } else {
                s.term_open = !s.term_open;
                cx.notify();
            }
        });
    }

    /// 展开底部终端面板并请求聚焦当前终端标签页（已展开时保持展开不误关闭）。
    pub fn open_term(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            s.term_open = true;
            s.focus_term_seq = s.focus_term_seq.saturating_add(1);
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.term_open = true);
            }
            cx.notify();
        });
    }

    pub fn toggle_wide(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.toggle_wide(p, cx);
            } else {
                s.dock_wide = !s.dock_wide;
                cx.notify();
            }
        });
    }

    pub fn toggle_semantic(cx: &mut App) -> bool {
        let mut next = true;
        Self::update_with_prefs(cx, |s, prefs, cx| {
            s.semantic = !s.semantic;
            next = s.semantic;
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.semantic = s.semantic);
            }
            cx.notify();
        });
        next
    }

    pub fn toggle_inbox(cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        handle.0.update(cx, |s, cx| {
            s.inbox_open = !s.inbox_open;
            if s.inbox_open {
                s.unread = false;
            }
            cx.notify();
        });
    }

    pub fn toggle_palette(open: Option<bool>, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let will_open = open.unwrap_or_else(|| !handle.0.read(cx).palette_open);
        if will_open {
            Self::sync_active_plugins(cx);
        }
        handle.0.update(cx, |s, cx| s.toggle_palette(open, cx));
    }

    pub fn open_settings(tab: Option<&str>, cx: &mut App) {
        Self::sync_active_plugins(cx);
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let tab_owned = tab.map(str::to_string);
        handle.0.update(cx, |s, cx| s.open_settings(tab_owned, cx));
    }

    /// 同步宿主当前已安装并启用的插件集合到 `ShellUiStore`，触发设置与面板按插件刷新显隐。
    pub fn set_active_plugins(active: std::collections::BTreeSet<String>, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        handle
            .0
            .update(cx, |s, cx| s.set_active_plugins(active, cx));
    }

    /// 从当前 `HostRuntime` 读取已安装且启用的插件并更新 UI 显隐缓存。
    pub fn sync_active_plugins(cx: &mut App) {
        let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned() else {
            return;
        };
        let active = zhuye_desktop_host::services::plugins::list_active_plugin_names(&host.agent);
        Self::set_active_plugins(active, cx);
    }

    /// 检查指定插件（裸名）当前在 UI 中是否处于已安装且启用状态。
    pub fn is_plugin_visible(name: &str, cx: &App) -> bool {
        cx.try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).is_plugin_active(name))
    }

    pub fn open_dock_tab(kind: DockTabKind, cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.open_dock_tab(kind, None, None, p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.open_dock_tab(kind, None, None, &fallback, cx);
            }
        });
    }

    pub fn close_dock_tab(id: &str, cx: &mut App) {
        let tab_id = id.to_string();
        Self::update_with_prefs(cx, move |s, prefs, cx| {
            if let Some(p) = prefs {
                s.close_dock_tab(&tab_id, p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.close_dock_tab(&tab_id, &fallback, cx);
            }
        });
    }

    pub fn activate_dock_tab(id: &str, cx: &mut App) {
        let tab_id = id.to_string();
        Self::update_with_prefs(cx, move |s, prefs, cx| {
            if s.open_tabs.iter().any(|t| t.id == tab_id) {
                s.active_tab_id = tab_id;
                s.dock_open = true;
                if let Some(p) = prefs {
                    let active_kind = s
                        .open_tabs
                        .iter()
                        .find(|t| t.id == s.active_tab_id)
                        .map(|t| t.kind.as_wire().to_string());
                    p.update(|d| {
                        d.shell_ui.dock_open = true;
                        if let Some(k) = active_kind {
                            d.shell_ui.active_kind = k;
                        }
                    });
                }
                cx.notify();
            }
        });
    }

    pub fn reopen_closed_tab(cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            if let Some(p) = prefs {
                s.reopen_closed_tab(p, cx);
            } else {
                let fallback = PreferencesStore::load_from(None);
                s.reopen_closed_tab(&fallback, cx);
            }
        });
    }

    pub fn set_inspector_tab(tab: InspectorTab, cx: &mut App) {
        Self::update_with_prefs(cx, |s, prefs, cx| {
            s.inspector_tab = tab;
            if let Some(p) = prefs {
                p.update(|d| d.shell_ui.inspector_tab = tab.as_wire().to_string());
            }
            cx.notify();
        });
    }

    pub fn toggle_full_view(tab_id: &str, cx: &mut App) {
        let Some(handle) = cx.try_global::<ShellUiHandle>().cloned() else {
            return;
        };
        let target = tab_id.to_string();
        handle.0.update(cx, |s, cx| {
            if s.full_view_tab_id.as_deref() == Some(target.as_str()) {
                s.full_view_tab_id = None;
            } else {
                s.full_view_tab_id = Some(target);
            }
            cx.notify();
        });
    }
}

pub(crate) fn toast_sig(
    toasts: &[crate::stores::types::Toast],
) -> (usize, Option<String>, Option<String>) {
    (
        toasts.len(),
        toasts.first().map(|t| t.id.clone()),
        toasts.last().map(|t| t.id.clone()),
    )
}

pub(crate) fn render_secondary_route_stub_panel(
    route: super::NavRoute,
    t: &crate::theme::tokens::ZhuyeTheme,
    cx: &App,
) -> gpui_kit::AnyElement {
    use gpui_kit::{
        IntoElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
    };
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .p(px(24.0))
        .child(
            div()
                .p(px(20.0))
                .rounded(px(crate::theme::tokens::RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .max_w(px(460.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(crate::ui::primitives::badge_pill(
                    route.path(),
                    t.accent_bg,
                    t.accent,
                    t,
                ))
                .child(
                    div()
                        .text_size(px(t.fs_base))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(format!("Route: {}", route.path())),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_3)
                        .child(crate::ui::primitives::tr("view.chat", cx)),
                )
                .child(
                    div().pt(px(4.0)).child(
                        crate::ui::primitives::pill_btn(
                            "route-back-chat",
                            crate::ui::primitives::tr("view.chat", cx),
                            true,
                            t,
                        )
                        .on_click(|_, _, cx| {
                            super::NavController::navigate(super::NavRoute::Chat, cx);
                        }),
                    ),
                ),
        )
        .into_any_element()
}
