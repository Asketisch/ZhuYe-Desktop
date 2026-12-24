//! 对话单轮末尾「本轮改动」文件列表与就地 Diff 展开卡。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::TurnFileChange;
use crate::ui::primitives::{badge_pill, tr};
use crate::widgets::code_diff::DiffViewerView;

/// 本轮改动摘要卡渲染上下文。
pub(crate) struct TurnChangesCardCtx<'a> {
    pub expanded: bool,
    pub active_diff_key: Option<&'a str>,
    pub diff_viewer: Option<Entity<DiffViewerView>>,
    pub theme: &'a ZhuyeTheme,
}

/// 渲染每轮末尾「本轮改动」摘要卡 + 就地 Diff 审查切换（对齐 `TurnChangesCard.tsx`）。
pub(crate) fn render_turn_changes_card<F1, F2>(
    turn_id: &str,
    changes: &[TurnFileChange],
    ctx: TurnChangesCardCtx<'_>,
    cx: &App,
    on_toggle_card: F1,
    on_toggle_diff: F2,
) -> AnyElement
where
    F1: Fn(&mut Window, &mut App) + 'static,
    F2: Fn(String, String, &mut Window, &mut App) + Clone + 'static,
{
    let (card_expanded, active_diff_key, diff_viewer, t) = (
        ctx.expanded,
        ctx.active_diff_key,
        ctx.diff_viewer,
        ctx.theme,
    );
    if changes.is_empty() {
        return div().into_any_element();
    }
    let total_added: usize = changes.iter().map(|c| c.added).sum();
    let total_removed: usize = changes.iter().map(|c| c.removed).sum();
    let hover = t.accent_soft;
    let card_sel = format!("changes-card-{turn_id}");
    let head_sel = format!("changes-{turn_id}");

    div()
        .id(gpui_kit::SharedString::from(card_sel.clone()))
        .debug_selector(move || card_sel.clone())
        .rounded(px(RADIUS_MD))
        .overflow_hidden()
        .bg(t.surface)
        .border_1()
        .border_color(t.accent_line)
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui_kit::SharedString::from(head_sel.clone()))
                .debug_selector(move || head_sel.clone())
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(7.0))
                .bg(t.accent_bg)
                .when(card_expanded, |s| {
                    s.border_b_1().border_color(t.accent_line)
                })
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| on_toggle_card(window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Icon::new(if card_expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size(px(12.0))
                            .text_color(t.accent),
                        )
                        .child(
                            Icon::new(IconName::File)
                                .size(px(13.0))
                                .text_color(t.accent),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("turnChanges.title", cx)),
                        )
                        .child(badge_pill(
                            changes.len().to_string(),
                            t.surface_2,
                            t.accent,
                            t,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(crate::ui::motion::diff_ratio_bar(
                            total_added,
                            total_removed,
                            46.0,
                            5.0,
                            t.diff_add_fg,
                            t.diff_del_fg,
                            t.surface_2,
                        ))
                        .child(badge_pill(
                            format!("+{total_added}"),
                            t.diff_add_bg,
                            t.diff_add_fg,
                            t,
                        ))
                        .child(badge_pill(
                            format!("−{total_removed}"),
                            t.diff_del_bg,
                            t.diff_del_fg,
                            t,
                        )),
                ),
        )
        .when(card_expanded, |this| {
            this.child(
                div()
                    .p(px(8.0))
                    .bg(t.bg_2)
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .children(changes.iter().enumerate().map(|(idx, ch)| {
                        let key = format!("{turn_id}:{}", ch.path);
                        let is_open = active_diff_key == Some(key.as_str());
                        let diff_text = ch.diff.clone();
                        let path_text = ch.path.clone();
                        let cb = on_toggle_diff.clone();
                        let short = short_rel_path(&ch.path);
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(RADIUS_XS))
                                    .bg(t.surface)
                                    .border_1()
                                    .border_color(if is_open { t.accent_line } else { t.line })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(t.fs_xs))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(div().text_color(t.fg).child(short))
                                            .when(ch.presented, |el| {
                                                el.child(badge_pill(
                                                    tr("turnChanges.presentedBadge", cx),
                                                    t.ok_bg,
                                                    t.ok,
                                                    t,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_color(t.diff_add_fg)
                                                    .child(format!("+{}", ch.added)),
                                            )
                                            .child(
                                                div()
                                                    .text_color(t.diff_del_fg)
                                                    .child(format!("−{}", ch.removed)),
                                            )
                                            .child({
                                                let diff_btn_id =
                                                    format!("rev-diff-{turn_id}-{idx}");
                                                let diff_btn_dbg = diff_btn_id.clone();
                                                div()
                                                    .id(gpui_kit::SharedString::from(diff_btn_id))
                                                    .debug_selector(move || diff_btn_dbg.clone())
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(RADIUS_XS))
                                                    .bg(if is_open {
                                                        t.accent_soft
                                                    } else {
                                                        t.fill
                                                    })
                                                    .text_color(if is_open {
                                                        t.accent
                                                    } else {
                                                        t.fg_2
                                                    })
                                                    .cursor_pointer()
                                                    .on_click(move |_, window, cx| {
                                                        cb(
                                                            path_text.clone(),
                                                            diff_text.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    })
                                                    .child(tr("inspector.tab.diff", cx))
                                            }),
                                    ),
                            )
                            .when(is_open && diff_viewer.is_some(), |el| {
                                el.child(
                                    div()
                                        .h(px(220.0))
                                        .rounded(px(RADIUS_SM))
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(t.line)
                                        .child(diff_viewer.clone().expect("checked")),
                                )
                            })
                    })),
            )
        })
        .into_any_element()
}

fn short_rel_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        path.to_string()
    } else {
        format!("…/{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    }
}
