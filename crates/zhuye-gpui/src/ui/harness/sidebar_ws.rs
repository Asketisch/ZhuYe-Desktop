//! 侧栏工作区分组头（折叠 / 创建会话 / 编辑・置顶・Worktrees・删除・管理下拉菜单）与超限会话折叠。

use std::collections::HashSet;

use gpui_kit::base::Popover;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::SessionInfo;

use crate::stores::PreferencesStore;
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_sections::{SidebarGroups, path_is_active_ws};
use crate::ui::harness::sidebar_ws_ops::render_workspace_menu;
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr, with_tooltip};

/// 单个工作区与全量会话区默认最多直接展示的主会话条数（超出显示「显示更多」可展开）。
pub const WS_SESSION_FOLD_LIMIT: usize = 5;

impl SidebarView {
    /// 渲染可折叠「工作区」大区块（头部折叠触发 + 一键展开/折叠 + `+` 添加工作区按钮 + 项目行）。
    pub(crate) fn render_workspaces_section(
        &mut self,
        groups: &SidebarGroups,
        active_id: Option<&str>,
        query: &str,
        pinned_set: &HashSet<String>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let sec_collapsed = self.workspaces_section_collapsed && query.is_empty();
        let any_ws_expanded = groups
            .ws_groups
            .iter()
            .any(|(p, _)| self.expanded_workspaces.contains(p));
        let all_paths: Vec<String> = groups.ws_groups.iter().map(|(p, _)| p.clone()).collect();
        let hover = t.fill;

        let header = div()
            .id("sb-workspaces-header")
            .debug_selector(|| "sb-workspaces-header".into())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.0))
            .child(with_tooltip(
                named_debug_selector(
                    div()
                        .id("sb-workspaces-toggle")
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_XS))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.workspaces_section_collapsed = !this.workspaces_section_collapsed;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg_3)
                                .child(tr("harness.sb.workspaces", cx)),
                        )
                        .child(
                            Icon::new(if sec_collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size(px(12.0))
                            .text_color(t.fg_4),
                        ),
                    &ElementId::from("sb-workspaces-toggle"),
                ),
                tr("sidebar.section.toggleWorkspaces", cx),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .when(!groups.ws_groups.is_empty(), |acts| {
                        acts.child(
                            icon_btn_tip(
                                "sb-ws-toggle-all",
                                if any_ws_expanded {
                                    gpui_kit::assets::IconName::ListChevronsDownUp
                                } else {
                                    gpui_kit::assets::IconName::ListChevronsUpDown
                                },
                                false,
                                tr(
                                    if any_ws_expanded {
                                        "sidebar.group.collapseAllSessions"
                                    } else {
                                        "sidebar.group.expandAllSessions"
                                    },
                                    cx,
                                ),
                                t,
                            )
                            .w(px(22.0))
                            .h(px(22.0))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.workspaces_section_collapsed = false;
                                    if any_ws_expanded {
                                        this.expanded_workspaces.clear();
                                    } else {
                                        this.expanded_workspaces.extend(all_paths.iter().cloned());
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .child(
                        icon_btn_tip(
                            "sb-ws-add",
                            IconName::Plus,
                            false,
                            tr("composer.topBar.addWorkspace", cx),
                            t,
                        )
                        .w(px(22.0))
                        .h(px(22.0))
                        .on_click(cx.listener(|this, _, _, cx| this.manage_projects_pick(cx))),
                    ),
            );

        let ws_items = if sec_collapsed {
            Vec::new()
        } else {
            groups
                .ws_groups
                .iter()
                .map(|(ws_path, list)| {
                    self.render_workspace_group(
                        ws_path, list, active_id, query, groups, pinned_set, t, cx,
                    )
                })
                .collect::<Vec<_>>()
        };

        div()
            .id("sb-workspaces-section")
            .debug_selector(|| "sb-workspaces-section".into())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(header)
            .when(
                !sec_collapsed && ws_items.is_empty() && !self.loading && query.is_empty(),
                |el| {
                    el.child(
                        div()
                            .px(px(6.0))
                            .py(px(3.0))
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_4)
                            .child(tr("composer.top.noWorkspaces", cx)),
                    )
                },
            )
            .children(ws_items)
    }

    /// 渲染单个工作区分组及其所属会话列表（默认紧凑单行，点击展开并支持超限「显示更多」折叠）。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_workspace_group(
        &mut self,
        ws_path: &str,
        list: &[SessionInfo],
        active_id: Option<&str>,
        query: &str,
        groups: &SidebarGroups,
        pinned_set: &HashSet<String>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let expanded = self.expanded_workspaces.contains(ws_path) || !query.is_empty();
        let ws_expanded = self.expanded_ws_sessions.contains(ws_path) || !query.is_empty();
        let is_active = path_is_active_ws(groups.active_ws.as_deref(), ws_path);
        let prefs_snap = cx.try_global::<PreferencesStore>().map(|p| p.snapshot());
        let is_ws_pinned = prefs_snap
            .as_ref()
            .is_some_and(|s| s.pinned_workspaces.iter().any(|p| p == ws_path));
        let default_name = ws_path
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .unwrap_or(ws_path)
            .to_string();
        let ws_label = prefs_snap
            .as_ref()
            .and_then(|s| s.workspace_aliases.get(ws_path))
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or(default_name);

        let shown_slice: &[SessionInfo] = if ws_expanded || list.len() <= WS_SESSION_FOLD_LIMIT {
            list
        } else {
            &list[..WS_SESSION_FOLD_LIMIT]
        };
        let mut rows = Vec::new();
        if expanded {
            for sess in shown_slice {
                let is_pinned = pinned_set.contains(&sess.session_id.to_string());
                rows.push(self.render_session_row(
                    sess,
                    "ws",
                    active_id,
                    &groups.children_map,
                    &groups.running_ids,
                    &groups.pending_flags,
                    is_pinned,
                    t,
                    cx,
                ));
            }
            if list.len() > WS_SESSION_FOLD_LIMIT && query.is_empty() {
                rows.push(self.render_ws_show_more_row(ws_path, ws_expanded, t, cx));
            }
        }

        let header = if self.rename_workspace_path.as_deref() == Some(ws_path)
            && let Some(input) = &self.rename_workspace_input
        {
            div().px(px(6.0)).py(px(3.0)).child(Input::new(input))
        } else {
            self.render_workspace_header_row(
                ws_path,
                &ws_label,
                list.len(),
                expanded,
                is_active,
                is_ws_pinned,
                t,
                cx,
            )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(header)
            .children(rows)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_workspace_header_row(
        &self,
        ws_path: &str,
        ws_label: &str,
        count: usize,
        expanded: bool,
        is_active: bool,
        is_ws_pinned: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let fill_hover = t.fill;
        let ws_toggle = ws_path.to_string();
        let ws_new = ws_path.to_string();
        let ws_more = ws_path.to_string();
        let ws_label_s = ws_label.to_string();
        let ws_id = ElementId::from(SharedString::from(format!("sb-ws-{ws_path}")));
        let new_id = ElementId::from(SharedString::from(format!("sb-ws-new-{ws_path}")));
        let more_id = ElementId::from(SharedString::from(format!("sb-ws-more-{ws_path}")));
        let pop_id = ElementId::from(SharedString::from(format!("sb-ws-pop-{ws_path}")));
        let menu_open = self.menu_workspace_path.as_deref() == Some(ws_path);

        let toggle_area = named_debug_selector(
            div()
                .id(ws_id.clone())
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(5.0))
                .px(px(6.0))
                .py(px(3.0))
                .rounded(px(RADIUS_XS))
                .cursor_pointer()
                .hover(move |s| s.bg(fill_hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_workspaces.remove(&ws_toggle) {
                        this.expanded_workspaces.insert(ws_toggle.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if expanded {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    })
                    .size(px(13.0))
                    .text_color(if is_active { t.accent } else { t.fg_3 }),
                )
                .when(is_ws_pinned, |row| {
                    row.child(
                        Icon::new(IconName::StarFill)
                            .size(px(10.0))
                            .text_color(t.accent),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(if is_active { t.fg } else { t.fg_2 })
                                .child(ws_label_s.clone()),
                        )
                        .when(is_active, |row| {
                            row.child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .flex_shrink_0()
                                    .rounded(px(99.0))
                                    .bg(t.accent),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(t.fs_xs - 1.0))
                        .text_color(t.fg_4)
                        .child(count.to_string()),
                ),
            &ws_id,
        );

        let weak_sb = cx.entity().downgrade();
        let weak_menu = cx.entity().downgrade();
        let ws_for_open = ws_more.clone();
        let ws_for_menu = ws_more.clone();
        let label_for_menu = ws_label_s;
        let more_btn = icon_btn_tip(
            more_id,
            IconName::Ellipsis,
            menu_open,
            tr("sidebar.group.actions", cx),
            t,
        )
        .w(px(22.0))
        .h(px(22.0))
        .into_any_element();

        let more_popover = Popover::new(pop_id)
            .anchor(Anchor::TopRight)
            .offset(px(4.0))
            .open(menu_open)
            .on_open_change(move |open, _, cx| {
                let _ = weak_sb.update(cx, |this, cx| {
                    if *open {
                        this.menu_workspace_path = Some(ws_for_open.clone());
                    } else if this.menu_workspace_path.as_deref() == Some(ws_for_open.as_str()) {
                        this.menu_workspace_path = None;
                    }
                    cx.notify();
                });
            })
            .trigger_with(move |_, _, _| more_btn)
            .content(move |_, _, cx| {
                let pt = theme(cx);
                render_workspace_menu(
                    &weak_menu,
                    &ws_for_menu,
                    &label_for_menu,
                    is_ws_pinned,
                    &pt,
                    cx,
                )
            });

        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(toggle_area)
            .child(
                icon_btn_tip(
                    new_id,
                    IconName::Plus,
                    false,
                    tr("sidebar.group.newChatIn", cx),
                    t,
                )
                .w(px(22.0))
                .h(px(22.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.new_chat_in_workspace(ws_new.clone(), cx);
                })),
            )
            .child(more_popover)
    }

    fn render_ws_show_more_row(
        &self,
        ws_path: &str,
        expanded: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let hover = t.fill;
        let ws_toggle = ws_path.to_string();
        let row_id = ElementId::from(SharedString::from(format!("sb-ws-show-more-{ws_path}")));
        div().child(named_debug_selector(
            div()
                .id(row_id.clone())
                .px(px(14.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .text_size(px(t.fs_xs))
                .text_color(t.fg_4)
                .cursor_pointer()
                .hover(move |s| s.bg(hover).text_color(t.fg_2))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_ws_sessions.remove(&ws_toggle) {
                        this.expanded_ws_sessions.insert(ws_toggle.clone());
                    }
                    cx.notify();
                }))
                .child(tr(
                    if expanded {
                        "sidebar.group.showLess"
                    } else {
                        "sidebar.group.showMore"
                    },
                    cx,
                )),
            &row_id,
        ))
    }
}
