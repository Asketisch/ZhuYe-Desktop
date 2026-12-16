//! 侧栏工作区分组头（折叠 / 创建会话 / 编辑・置顶・Worktrees・删除・管理下拉菜单）与超限会话折叠。

use std::collections::HashSet;

use gpui_kit::base::Popover;
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_protocol::SessionInfo;

use crate::stores::PreferencesStore;
use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_sections::{
    SidebarGroups, SidebarWsMeta, meta_is_active, path_is_active_ws,
};
use crate::ui::harness::sidebar_ws_ops::render_add_workspace_menu;
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr, with_tooltip};

/// 单个工作区与全量会话区默认最多直接展示的主会话条数（超出显示「显示更多」可展开）。
pub const WS_SESSION_FOLD_LIMIT: usize = 5;
/// 左侧栏「工作区」区块默认最多直接展示的工作区目录数（超出折叠为「显示更多」）。
pub const WS_GROUP_FOLD_LIMIT: usize = 5;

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

        let add_menu_open = self.add_ws_menu_open;
        let weak_add_sb = cx.entity().downgrade();
        let weak_add_menu = weak_add_sb.clone();
        let add_btn = icon_btn_tip(
            "sb-ws-add",
            IconName::Plus,
            add_menu_open,
            tr("composer.topBar.addWorkspace", cx),
            t,
        )
        .w(px(22.0))
        .h(px(22.0))
        .into_any_element();
        let add_popover = Popover::new("sb-ws-add-pop")
            .anchor(Anchor::TopRight)
            .offset(px(4.0))
            .open(add_menu_open)
            .on_open_change(move |open, _, cx| {
                let _ = weak_add_sb.update(cx, |this, cx| {
                    this.add_ws_menu_open = *open;
                    cx.notify();
                });
            })
            .trigger_with(move |_, _, _| add_btn)
            .content(move |_, _, cx| {
                let pt = theme(cx);
                render_add_workspace_menu(&weak_add_menu, &pt, cx)
            });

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
                    .child(add_popover),
            );

        let total_ws = groups.ws_groups.len();
        let should_fold_ws =
            query.is_empty() && !self.workspaces_expanded && total_ws > WS_GROUP_FOLD_LIMIT;
        let visible_ws = if should_fold_ws {
            &groups.ws_groups[..WS_GROUP_FOLD_LIMIT]
        } else {
            &groups.ws_groups[..]
        };
        let ws_items = if sec_collapsed {
            Vec::new()
        } else {
            visible_ws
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
                            .child(tr("composer.top.noWorkspace", cx)),
                    )
                },
            )
            .children(ws_items)
            .when(
                !sec_collapsed && query.is_empty() && total_ws > WS_GROUP_FOLD_LIMIT,
                |el| {
                    let hidden = total_ws.saturating_sub(WS_GROUP_FOLD_LIMIT);
                    el.child(self.render_workspaces_show_more_row(hidden, t, cx))
                },
            )
    }

    /// 渲染单个工作区分组及其所属会话列表（默认紧凑单行，点击展开并支持超限「显示更多」折叠）。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_workspace_group(
        &mut self,
        ws_key: &str,
        list: &[SessionInfo],
        active_id: Option<&str>,
        query: &str,
        groups: &SidebarGroups,
        pinned_set: &HashSet<String>,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let meta = groups
            .ws_meta
            .get(ws_key)
            .cloned()
            .unwrap_or_else(|| SidebarWsMeta {
                key: ws_key.to_string(),
                path: ws_key.to_string(),
                remote_host: None,
                label: String::new(),
            });
        let expanded = self.expanded_workspaces.contains(ws_key) || !query.is_empty();
        let ws_expanded = self.expanded_ws_sessions.contains(ws_key) || !query.is_empty();
        let is_active = if groups.ws_meta.contains_key(ws_key) {
            meta_is_active(
                groups.active_ws.as_deref(),
                groups.active_ws_remote_host.as_deref(),
                &meta,
            )
        } else {
            path_is_active_ws(groups.active_ws.as_deref(), &meta.path)
        };
        let prefs_snap = cx.try_global::<PreferencesStore>().map(|p| p.snapshot());
        let is_ws_pinned = prefs_snap.as_ref().is_some_and(|s| {
            s.pinned_workspaces
                .iter()
                .any(|p| p == ws_key || (meta.remote_host.is_none() && p == &meta.path))
        });
        let default_name = meta
            .path
            .rsplit(['/', '\\'])
            .find(|s| !s.is_empty())
            .filter(|_| !meta.label.trim().is_empty())
            .map(|_| meta.label.clone())
            .unwrap_or_else(|| {
                meta.path
                    .rsplit(['/', '\\'])
                    .find(|s| !s.is_empty())
                    .unwrap_or(&meta.path)
                    .to_string()
            });
        let ws_label = prefs_snap
            .as_ref()
            .and_then(|s| {
                s.workspace_aliases.get(ws_key).or_else(|| {
                    meta.remote_host
                        .is_none()
                        .then(|| s.workspace_aliases.get(&meta.path))
                        .flatten()
                })
            })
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
                rows.push(self.render_ws_show_more_row(ws_key, ws_expanded, t, cx));
            }
        }

        let header = if self.rename_workspace_path.as_deref() == Some(ws_key)
            && let Some(input) = &self.rename_workspace_input
        {
            div().px(px(6.0)).py(px(3.0)).child(Input::new(input))
        } else {
            self.render_workspace_header_row(
                &meta,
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
}
