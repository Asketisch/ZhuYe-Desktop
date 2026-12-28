//! 侧栏单条会话行渲染（状态点 / 待处理角标 / 标题 / 子代理折叠 / 右键操作菜单）。

use std::collections::{HashMap, HashSet};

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
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, named_debug_selector, status_dot, theme, tr, tr_vars};

/// 父行下默认最多展开的子代理会话条数（超出折叠）。
pub const SUB_SESSION_FOLD_LIMIT: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingFlag {
    Ask,
    Plan,
}

impl SidebarView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_session_row(
        &mut self,
        sess: &SessionInfo,
        scope: &str,
        active_id: Option<&str>,
        children_map: &HashMap<String, Vec<SessionInfo>>,
        running_ids: &HashSet<String>,
        pending_flags: &HashMap<String, PendingFlag>,
        is_pinned: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let sid = sess.session_id.to_string();
        let scope_key = format!("{scope}:{sid}");
        let is_selected = active_id == Some(sid.as_str());
        let is_running = running_ids.contains(&sid);
        let pending = pending_flags.get(&sid).copied();
        let title = session_display_title(sess, cx);
        let rel_time = format_relative_time(sess.started_at, cx);
        let sub_kids = children_map.get(&sid).cloned().unwrap_or_default();
        let sub_collapsed = self.collapsed_sub_parents.contains(&sid);
        let sub_expanded = self.expanded_sub_parents.contains(&sid);
        let fill = t.fill;

        if self.rename_session_key.as_deref() == Some(scope_key.as_str())
            && let Some(input) = &self.rename_input
        {
            return div().px(px(8.0)).py(px(3.0)).child(Input::new(input));
        }

        let sid_open = sid.clone();
        let sid_toggle_sub = sid.clone();
        let key_more = scope_key.clone();
        let sid_fold = sid.clone();
        let menu_open = self.menu_session_key.as_deref() == Some(scope_key.as_str());
        let shown_kids: &[SessionInfo] = if sub_expanded {
            &sub_kids
        } else {
            &sub_kids[..sub_kids.len().min(SUB_SESSION_FOLD_LIMIT)]
        };

        div()
            .flex()
            .flex_col()
            .gap(px(1.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .py(px(if t.compact { 2.0 } else { 4.0 }))
                    .rounded(px(RADIUS_SM))
                    .bg(if is_selected {
                        t.fill
                    } else {
                        t.bg.opacity(0.0)
                    })
                    .hover(move |s| s.bg(fill))
                    .child({
                        let sess_id = scoped_sb_id(scope, "sb-sess-", &sid);
                        named_debug_selector(
                            div()
                                .id(sess_id.clone())
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .overflow_hidden()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    NavController::open_session(sid_open.clone(), cx);
                                })
                                .child(status_dot(
                                    format!("sb-sess-dot-{scope}-{sid}"),
                                    6.0,
                                    if is_running {
                                        t.accent
                                    } else if is_selected {
                                        t.ok
                                    } else {
                                        t.fg_4.opacity(0.5)
                                    },
                                    is_running,
                                ))
                                .when_some(pending, |el, flag| {
                                    el.child(badge_pill(
                                        match flag {
                                            PendingFlag::Plan => "plan",
                                            PendingFlag::Ask => "?",
                                        },
                                        t.warn_bg,
                                        t.warn,
                                        t,
                                    ))
                                })
                                .when(is_pinned, |el| {
                                    el.child(
                                        Icon::new(IconName::StarFill)
                                            .size(px(10.0))
                                            .text_color(t.accent),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .text_size(px(t.fs_sm))
                                        .text_color(if is_selected { t.fg } else { t.fg_2 })
                                        .child(title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs - 1.0))
                                        .text_color(if is_running { t.accent } else { t.fg_4 })
                                        .child(rel_time),
                                ),
                            &sess_id,
                        )
                    })
                    .when(!sub_kids.is_empty(), |el| {
                        let sub_id = scoped_sb_id(scope, "sb-sub-toggle-", &sid);
                        el.child(named_debug_selector(
                            div()
                                .id(sub_id.clone())
                                .p(px(2.0))
                                .rounded(px(RADIUS_XS))
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.collapsed_sub_parents.remove(&sid_toggle_sub) {
                                        this.collapsed_sub_parents.insert(sid_toggle_sub.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    Icon::new(if sub_collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(px(12.0))
                                    .text_color(t.fg_4),
                                ),
                            &sub_id,
                        ))
                    })
                    .child({
                        let more_id = scoped_sb_id(scope, "sb-more-", &sid);
                        let pop_id = scoped_sb_id(scope, "sb-more-pop-", &sid);
                        let weak_sb = cx.entity().downgrade();
                        let weak_pop = cx.entity().downgrade();
                        let k_menu = key_more.clone();
                        let k_ren = scope_key.clone();
                        let (s_pin, s_ren, s_fork, s_exp, s_arc, s_del) = (
                            sid.clone(),
                            sid.clone(),
                            sid.clone(),
                            sid.clone(),
                            sid.clone(),
                            sid.clone(),
                        );
                        let title_ren = title.clone();
                        let more_btn = named_debug_selector(
                            div()
                                .id(more_id.clone())
                                .p(px(2.0))
                                .rounded(px(RADIUS_XS))
                                .cursor_pointer()
                                .hover(move |s| s.bg(fill))
                                .child(
                                    Icon::new(IconName::Ellipsis)
                                        .size(px(12.0))
                                        .text_color(t.fg_4),
                                ),
                            &more_id,
                        )
                        .into_any_element();

                        Popover::new(pop_id)
                            .anchor(Anchor::TopRight)
                            .offset(px(4.0))
                            .open(menu_open)
                            .on_open_change(move |open, _, cx| {
                                let _ = weak_sb.update(cx, |this, cx| {
                                    if *open {
                                        this.menu_session_key = Some(k_menu.clone());
                                    } else if this.menu_session_key.as_deref()
                                        == Some(k_menu.as_str())
                                    {
                                        this.menu_session_key = None;
                                    }
                                    cx.notify();
                                });
                            })
                            .trigger_with(move |_, _, _| more_btn)
                            .content(move |_, _, cx| {
                                let pt = theme(cx);
                                render_session_dropdown_menu(
                                    &weak_pop, &k_ren, &s_pin, &s_ren, &title_ren, &s_fork, &s_exp,
                                    &s_arc, &s_del, is_pinned, &pt, cx,
                                )
                            })
                    }),
            )
            .when(!sub_kids.is_empty() && !sub_collapsed, |el| {
                let total_kids = sub_kids.len();
                el.child(
                    div()
                        .ml(px(16.0))
                        .pl(px(8.0))
                        .border_l_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .children(shown_kids.iter().map(|kid| {
                            let parent_id = sid.clone();
                            let child_id = kid.session_id.to_string();
                            let child_title = session_display_title(kid, cx);
                            let sub_row_id = scoped_sb_id(scope, "sb-sub-", &child_id);
                            named_debug_selector(
                                div()
                                    .id(sub_row_id.clone())
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .rounded(px(RADIUS_XS))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(fill))
                                    .on_click(move |_, _, cx| {
                                        NavController::open_sub_session(
                                            parent_id.clone(),
                                            child_id.clone(),
                                            cx,
                                        );
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_3)
                                            .child(child_title),
                                    ),
                                &sub_row_id,
                            )
                        }))
                        .when(total_kids > SUB_SESSION_FOLD_LIMIT, |sub| {
                            sub.child(
                                div()
                                    .id(scoped_sb_id(scope, "sb-sub-more-", &sid))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .text_size(px(t.fs_xs - 1.0))
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.expanded_sub_parents.remove(&sid_fold) {
                                            this.expanded_sub_parents.insert(sid_fold.clone());
                                        }
                                        cx.notify();
                                    }))
                                    .child(if sub_expanded {
                                        tr("harness.sb.subCollapse", cx)
                                    } else {
                                        tr_vars(
                                            "sidebar.subagentsMore",
                                            &[(
                                                "count",
                                                (total_kids - SUB_SESSION_FOLD_LIMIT).to_string(),
                                            )],
                                            cx,
                                        )
                                    }),
                            )
                        }),
                )
            })
    }
}

pub(crate) fn session_display_title(sess: &SessionInfo, cx: &App) -> String {
    sess.title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| tr("harness.sb.untitled", cx))
}

fn format_relative_time(started_at: chrono::DateTime<chrono::Utc>, cx: &App) -> String {
    let secs = (chrono::Utc::now() - started_at).num_seconds().max(0);
    if secs < 60 {
        tr("harness.sb.timeNow", cx)
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

fn scoped_sb_id(scope: &str, prefix: &str, id: &str) -> ElementId {
    let raw = if scope == "all" {
        format!("{prefix}{id}")
    } else {
        format!("{prefix}{scope}-{id}")
    };
    ElementId::from(SharedString::from(raw))
}

/// 渲染挂载在会话行右侧 `...` 按钮正下方的垂直下拉操作菜单。
#[allow(clippy::too_many_arguments)]
fn render_session_dropdown_menu(
    weak_sb: &gpui_kit::WeakEntity<SidebarView>,
    k_ren: &str,
    s_pin: &str,
    s_ren: &str,
    title_ren: &str,
    s_fork: &str,
    s_exp: &str,
    s_arc: &str,
    s_del: &str,
    is_pinned: bool,
    t: &ZhuyeTheme,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (w1, w2, w3, w4, w5, w6) = (
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
        weak_sb.clone(),
    );
    let (p1, kr2, r2, t2, f3, e4, a5, d6) = (
        s_pin.to_string(),
        k_ren.to_string(),
        s_ren.to_string(),
        title_ren.to_string(),
        s_fork.to_string(),
        s_exp.to_string(),
        s_arc.to_string(),
        s_del.to_string(),
    );
    let pin_key = if is_pinned {
        "harness.sb.unpin"
    } else {
        "harness.sb.pin"
    };

    div()
        .id("sb-session-menu")
        .debug_selector(|| "sb-session-menu".into())
        .w(px(148.0))
        .p(px(4.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(menu_list_item(
            "sb-act-pin",
            tr(pin_key, cx),
            false,
            t,
            move |_, _, cx| {
                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                    prefs.toggle_pinned_session(&p1);
                }
                let _ = w1.update(cx, |this, cx| {
                    this.menu_session_key = None;
                    cx.notify();
                });
            },
        ))
        .child(menu_list_item(
            "sb-act-rename",
            tr("common.rename", cx),
            false,
            t,
            move |_, window, cx| {
                let _ = w2.update(cx, |this, cx| {
                    this.begin_rename(kr2.clone(), r2.clone(), t2.clone(), window, cx);
                });
            },
        ))
        .child(menu_list_item(
            "sb-act-fork",
            tr("threads.fork", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w3.update(cx, |this, cx| this.fork_session(f3.clone(), cx));
            },
        ))
        .child(menu_list_item(
            "sb-act-export",
            tr("common.export", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w4.update(cx, |this, cx| this.export_markdown(e4.clone(), cx));
            },
        ))
        .child(menu_list_item(
            "sb-act-archive",
            tr("threads.archive", cx),
            false,
            t,
            move |_, _, cx| {
                let _ = w5.update(cx, |this, cx| this.archive_session(a5.clone(), cx));
            },
        ))
        .child(div().h(px(1.0)).w_full().my(px(2.0)).bg(t.line))
        .child(menu_list_item(
            "sb-act-delete",
            tr("common.delete", cx),
            true,
            t,
            move |_, _, cx| {
                let _ = w6.update(cx, |this, cx| this.delete_session(d6.clone(), cx));
            },
        ))
}

fn menu_list_item<F>(
    id: &'static str,
    text: String,
    danger: bool,
    t: &ZhuyeTheme,
    on_click: F,
) -> gpui_kit::Stateful<gpui_kit::Div>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    let elem_id: ElementId = id.into();
    named_debug_selector(
        div()
            .id(elem_id.clone())
            .w_full()
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_XS))
            .text_size(px(t.fs_xs))
            .text_color(if danger { t.danger } else { t.fg_2 })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_click)
            .child(text),
        &elem_id,
    )
}
