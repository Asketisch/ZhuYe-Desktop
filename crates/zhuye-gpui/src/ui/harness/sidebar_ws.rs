//! 侧栏工作区分组头（折叠 / 创建会话 / 编辑・置顶・Worktrees・删除・管理下拉菜单）与超限会话折叠。

use std::collections::HashSet;

use gpui_kit::base::Popover;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_protocol::SessionInfo;

use crate::stores::PreferencesStore;
use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_sections::SidebarGroups;
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr};
use crate::ui::settings::provider_icons::ui_icon_pencil;

/// 单个工作区默认最多直接展示的主会话条数（超出显示「显示更多」可展开）。
pub const WS_SESSION_FOLD_LIMIT: usize = 5;

impl SidebarView {
    /// 渲染单个工作区分组及其所属会话列表（含超限「显示更多」折叠）。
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
        let collapsed = self.collapsed_workspaces.contains(ws_path) && query.is_empty();
        let ws_expanded = self.expanded_ws_sessions.contains(ws_path) || !query.is_empty();
        let is_unassigned = ws_path == tr("sidebar.group.noWorkspace", cx);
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
        if !collapsed {
            for sess in shown_slice {
                let is_pinned = pinned_set.contains(&sess.session_id.to_string());
                rows.push(self.render_session_row(
                    sess,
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
                collapsed,
                is_unassigned,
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
        collapsed: bool,
        is_unassigned: bool,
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
                    if !this.collapsed_workspaces.remove(&ws_toggle) {
                        this.collapsed_workspaces.insert(ws_toggle.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if collapsed {
                        IconName::Folder
                    } else {
                        IconName::FolderOpen
                    })
                    .size(px(13.0))
                    .text_color(t.fg_3),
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
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg_2)
                        .child(ws_label_s.clone()),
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
            .when(!is_unassigned, |row| {
                row.child(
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
            })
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

fn render_workspace_menu(
    weak_sb: &gpui_kit::WeakEntity<SidebarView>,
    ws_path: &str,
    ws_label: &str,
    is_pinned: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (w1, w2, w3, w4, w5) = (
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
    );
    let (p1, p2, p3, p4) = (
        ws_path.to_string(),
        ws_path.to_string(),
        ws_path.to_string(),
        ws_path.to_string(),
    );
    let lbl = ws_label.to_string();

    div()
        .id("sb-ws-menu")
        .debug_selector(|| "sb-ws-menu".into())
        .w(px(164.0))
        .p(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(ws_menu_item(
            "sb-ws-act-worktrees",
            Icon::new(IconName::Frame),
            tr("git.worktrees", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w1.update(cx, |this, cx| this.open_workspace_worktrees(p1.clone(), cx));
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-edit",
            ui_icon_pencil(),
            tr("sidebar.group.editProject", cx),
            false,
            t,
            move |_, window, cx| {
                let _ = w2.update(cx, |this, cx| {
                    this.begin_rename_workspace(p2.clone(), lbl.clone(), window, cx);
                });
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-pin",
            Icon::new(if is_pinned {
                IconName::StarFill
            } else {
                IconName::Star
            }),
            tr(
                if is_pinned {
                    "harness.sb.unpin"
                } else {
                    "harness.sb.pin"
                },
                cx,
            ),
            false,
            t,
            move |_, _, cx| {
                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                    prefs.toggle_pinned_workspace(&p3);
                }
                let _ = w3.update(cx, |this, cx| {
                    this.menu_workspace_path = None;
                    cx.notify();
                });
            },
        ))
        .child(ws_menu_item(
            "sb-ws-act-delete",
            Icon::new(IconName::Delete),
            tr("sidebar.group.deleteProject", cx),
            true,
            t,
            move |_, _, cx| {
                let _ = w4.update(cx, |this, cx| this.delete_workspace_project(p4.clone(), cx));
            },
        ))
        .child(div().h(px(1.0)).w_full().my(px(2.0)).bg(t.line))
        .child(ws_menu_item(
            "sb-ws-act-manage",
            Icon::new(IconName::Folder),
            tr("sidebar.group.manageProjects", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w5.update(cx, |this, cx| this.manage_projects_pick(cx));
            },
        ))
}

fn ws_menu_item<F>(
    id: &'static str,
    icon: Icon,
    label: String,
    danger: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> gpui_kit::Stateful<gpui_kit::Div>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    let fg = if danger { t.danger } else { t.fg_2 };
    let elem_id: ElementId = id.into();
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(t.fs_xs))
            .text_color(fg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_click)
            .child(icon.size(px(13.0)).text_color(fg))
            .child(label),
        &elem_id,
    )
}
