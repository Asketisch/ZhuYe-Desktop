//! 对话单轮末尾「本轮改动」文件列表与就地 Diff 展开卡。

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::TurnFileChange;
use crate::ui::primitives::tr;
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
    let hover = t.fill;

    div()
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .child(
            div()
                .id(gpui_kit::SharedString::from(format!("changes-{turn_id}")))
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(6.0))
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
                            .text_color(t.fg_4),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg_2)
                                .child(format!(
                                    "{} ({})",
                                    tr("turnChanges.title", cx),
                                    changes.len()
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(t.fs_xs))
                        .child(
                            div()
                                .text_color(t.diff_add_fg)
                                .child(format!("+{total_added}")),
                        )
                        .child(
                            div()
                                .text_color(t.diff_del_fg)
                                .child(format!("−{total_removed}")),
                        ),
                ),
        )
        .when(card_expanded, |this| {
            this.child(
                div()
                    .px(px(10.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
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
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(t.fs_xs))
                                    .child(div().text_color(t.fg_2).child(short))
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
                                            .child(
                                                div()
                                                    .id(gpui_kit::SharedString::from(format!(
                                                        "rev-diff-{turn_id}-{idx}"
                                                    )))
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
                                                    .child(tr("inspector.tab.diff", cx)),
                                            ),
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
