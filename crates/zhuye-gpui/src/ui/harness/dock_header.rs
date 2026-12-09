//! 右侧 Dock 顶部多标签页切换条与快捷工具簇渲染。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use super::dock::DockPanelView;
use crate::stores::{DockTabKind, ShellUiStore};
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{icon_btn_tip, tr};

/// 渲染右侧 Dock 顶部标签条、新建页签按钮及右侧快捷动作区（恢复关闭/浏览器/模型榜单/加宽/全屏）。
pub(super) fn render_dock_header(
    shell: &ShellUiStore,
    active_kind: DockTabKind,
    active_id: String,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Div {
    let hover = t.fill;
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .px(px(6.0))
        .py(px(4.0))
        .border_b_1()
        .border_color(t.line)
        .bg(t.surface)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(3.0))
                .overflow_hidden()
                .children(shell.open_tabs.iter().map(|tab| {
                    let is_active = tab.id == shell.active_tab_id;
                    let tid = tab.id.clone();
                    let close_id = tab.id.clone();
                    let title = DockPanelView::tab_title(tab.kind, &tab.title, cx);
                    let tab_icon = tab_kind_icon(tab.kind);
                    div()
                        .id(SharedString::from(format!("dock-tab-{}", tab.id)))
                        .debug_selector({
                            let wire = tab.kind.as_wire();
                            move || format!("dock-tab-kind-{wire}")
                        })
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_SM))
                        .bg(if is_active {
                            t.surface_2
                        } else {
                            t.bg.opacity(0.0)
                        })
                        .border_1()
                        .border_color(if is_active { t.line } else { t.bg.opacity(0.0) })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| ShellActions::activate_dock_tab(&tid, cx))
                        .child(Icon::new(tab_icon).size(px(11.0)).text_color(if is_active {
                            t.fg_2
                        } else {
                            t.fg_4
                        }))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(if is_active { t.fg } else { t.fg_3 })
                                .child(title),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("dock-tab-close-{}", tab.id)))
                                .debug_selector({
                                    let cid = tab.id.clone();
                                    move || format!("dock-tab-close-{cid}")
                                })
                                .p(px(1.0))
                                .rounded(px(RADIUS_XS))
                                .hover(move |s| s.bg(hover))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    ShellActions::close_dock_tab(&close_id, cx);
                                })
                                .child(
                                    Icon::new(IconName::Close).size(px(10.0)).text_color(t.fg_4),
                                ),
                        )
                }))
                .child(
                    icon_btn_tip(
                        "dock-new-tab",
                        IconName::Plus,
                        false,
                        tr("harness.dock.addTab", cx),
                        t,
                    )
                    .flex_shrink_0()
                    .on_click(|_, _, cx| {
                        ShellActions::open_dock_tab(DockTabKind::NewTab, cx);
                    }),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(2.0))
                .when(!shell.closed_tabs.is_empty(), |el| {
                    el.child(
                        icon_btn_tip(
                            "dock-reopen",
                            IconName::Undo2,
                            false,
                            tr("harness.dock.recentlyClosed", cx),
                            t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::reopen_closed_tab(cx);
                        }),
                    )
                })
                .child(
                    icon_btn_tip(
                        "dock-quick-leaderboards",
                        IconName::ChartPie,
                        active_kind == DockTabKind::Leaderboards,
                        tr("leaderboards.tabTitle", cx),
                        t,
                    )
                    .on_click(|_, _, cx| {
                        ShellActions::open_dock_tab(DockTabKind::Leaderboards, cx);
                    }),
                )
                .child(
                    icon_btn_tip(
                        "dock-quick-browser",
                        IconName::Globe,
                        active_kind == DockTabKind::Browser,
                        tr("harness.dock.browser", cx),
                        t,
                    )
                    .on_click(|_, _, cx| {
                        ShellActions::open_dock_tab(DockTabKind::Browser, cx);
                    }),
                )
                .child(
                    icon_btn_tip(
                        "dock-wide",
                        IconName::ChevronsUpDown,
                        shell.dock_wide,
                        tr("harness.dock.wide", cx),
                        t,
                    )
                    .on_click(|_, _, cx| ShellActions::toggle_wide(cx)),
                )
                .child(
                    icon_btn_tip(
                        "dock-full",
                        IconName::Maximize,
                        shell.full_view_tab_id.is_some(),
                        tr("harness.dock.fullView", cx),
                        t,
                    )
                    .on_click(move |_, _, cx| {
                        if !active_id.is_empty() {
                            ShellActions::toggle_full_view(&active_id, cx);
                        }
                    }),
                ),
        )
}

fn tab_kind_icon(kind: DockTabKind) -> IconName {
    match kind {
        DockTabKind::Inspector | DockTabKind::Usage => IconName::Inspector,
        DockTabKind::Review => IconName::FileText,
        DockTabKind::Files => IconName::Folder,
        DockTabKind::Browser => IconName::Globe,
        DockTabKind::Agents => IconName::Bot,
        DockTabKind::Plan => IconName::BookOpen,
        DockTabKind::Leaderboards => IconName::ChartPie,
        DockTabKind::NewTab => IconName::File,
    }
}
