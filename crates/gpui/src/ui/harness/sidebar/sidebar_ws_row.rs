//! 侧栏工作区分组标题行渲染（本地文件夹 / SSH 远程主机图标、徽标、提示、新建按钮与操作菜单）。

use gpui_kit::base::Popover;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Anchor, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::harness::sidebar_sections::SidebarWsMeta;
use crate::ui::harness::sidebar_ws_ops::render_workspace_menu;
use crate::ui::primitives::{icon_btn_tip, named_debug_selector, theme, tr, tr_vars, with_tooltip};

impl SidebarView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_workspace_header_row(
        &self,
        meta: &SidebarWsMeta,
        ws_label: &str,
        count: usize,
        expanded: bool,
        is_active: bool,
        is_ws_pinned: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let fill_hover = t.fill;
        let ws_key = meta.key.as_str();
        let ws_path = meta.path.as_str();
        let remote_host = meta.remote_host.clone();
        let is_remote = remote_host.is_some();
        let ws_toggle = ws_key.to_string();
        let key_new = ws_key.to_string();
        let path_new = ws_path.to_string();
        let host_new = remote_host.clone();
        let key_more = ws_key.to_string();
        let path_more = ws_path.to_string();
        let ws_label_s = ws_label.to_string();
        let ws_id = ElementId::from(SharedString::from(format!("sb-ws-{ws_key}")));
        let new_id = ElementId::from(SharedString::from(format!("sb-ws-new-{ws_key}")));
        let more_id = ElementId::from(SharedString::from(format!("sb-ws-more-{ws_key}")));
        let pop_id = ElementId::from(SharedString::from(format!("sb-ws-pop-{ws_key}")));
        let menu_open = self.menu_workspace_path.as_deref() == Some(ws_key);

        let toggle_row = named_debug_selector(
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
                    if is_remote {
                        Icon::new(gpui_kit::assets::IconName::Server)
                    } else if expanded {
                        Icon::new(IconName::FolderOpen)
                    } else {
                        Icon::new(IconName::Folder)
                    }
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
                        .when(is_remote, |row| {
                            let badge_txt = remote_host
                                .as_deref()
                                .filter(|h| {
                                    zhuye_desktop_host::parse_tailscale_peer_key(h).is_some()
                                })
                                .map(|_| "TS".to_string())
                                .unwrap_or_else(|| tr("sidebar.group.sshBadge", cx));
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(4.0))
                                    .py(px(1.0))
                                    .rounded(px(RADIUS_XS))
                                    .bg(t.accent_soft)
                                    .border_1()
                                    .border_color(t.accent_line)
                                    .text_size(px(9.0))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.accent)
                                    .child(badge_txt),
                            )
                        })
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
        let toggle_area = if let Some(ref host) = remote_host {
            with_tooltip(
                toggle_row,
                tr_vars(
                    "sidebar.group.sshTooltip",
                    &[("host", host.clone()), ("path", ws_path.to_string())],
                    cx,
                ),
            )
            .into_any_element()
        } else {
            toggle_row.into_any_element()
        };

        let weak_sb = cx.entity().downgrade();
        let weak_menu = cx.entity().downgrade();
        let key_for_open = key_more.clone();
        let key_for_menu = key_more;
        let path_for_menu = path_more;
        let host_for_menu = remote_host;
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
                        this.menu_workspace_path = Some(key_for_open.clone());
                    } else if this.menu_workspace_path.as_deref() == Some(key_for_open.as_str()) {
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
                    &key_for_menu,
                    &path_for_menu,
                    host_for_menu.clone(),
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
                    this.new_chat_in_workspace_entry(
                        key_new.clone(),
                        path_new.clone(),
                        host_new.clone(),
                        cx,
                    );
                })),
            )
            .child(more_popover)
    }
}
