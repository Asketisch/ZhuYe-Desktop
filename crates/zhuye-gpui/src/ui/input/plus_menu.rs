//! Composer `+` 按钮触发的垂直浮动操作菜单（文件/图片附件、`@`、`斜杠`、`计划`、`目标` 及快捷模板）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, px,
};

use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::input::composer::StagedAttachment;
use crate::ui::primitives::{named_debug_selector, tr};

/// 渲染 Composer 内已暂存的文件/图片附件胶囊列表。
pub(crate) fn render_attachments_strip<F>(
    attachments: &[StagedAttachment],
    t: &ZhuyeTheme,
    on_remove: F,
) -> AnyElement
where
    F: Fn(usize, &mut Window, &mut App) + Clone + 'static,
{
    div()
        .px(px(10.0))
        .pt(px(8.0))
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .children(attachments.iter().enumerate().map(|(idx, att)| {
            let label = match att {
                StagedAttachment::File { name, .. } => name.clone(),
                StagedAttachment::Image { name, .. } => format!("🖼 {name}"),
            };
            let rm = on_remove.clone();
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(RADIUS_XS))
                .bg(t.fill)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(label)
                .child(
                    div()
                        .id(SharedString::from(format!("att-rm-{idx}")))
                        .cursor_pointer()
                        .text_color(t.fg_4)
                        .on_click(move |_, window, cx| rm(idx, window, cx))
                        .child("×"),
                )
        }))
        .into_any_element()
}

/// `+` 加号触发的垂直浮动操作菜单（紧贴在 `+` 按钮正上方弹出）。
pub(crate) fn render_plus_menu<F>(t: &ZhuyeTheme, cx: &App, on_action: F) -> AnyElement
where
    F: Fn(&'static str, &mut Window, &mut App) + Clone + 'static,
{
    let primary: [(&'static str, IconName, String); 4] = [
        ("file", IconName::File, tr("composer.plus.attachFile", cx)),
        ("image", IconName::Eye, tr("composer.plus.attachImage", cx)),
        ("mention", IconName::Search, tr("composer.plus.mention", cx)),
        (
            "slash",
            IconName::SquareTerminal,
            tr("composer.plus.slash", cx),
        ),
    ];
    let modes: [(&'static str, IconName, String); 2] = [
        ("plan", IconName::Check, tr("composer.plus.plan", cx)),
        ("goal", IconName::Star, tr("composer.plus.goal", cx)),
    ];
    let starters: [(&'static str, IconName, String); 4] = [
        (
            "starter-explain",
            IconName::BookOpen,
            tr("home.starter.explain.label", cx),
        ),
        (
            "starter-tests",
            IconName::Play,
            tr("home.starter.tests.label", cx),
        ),
        (
            "starter-review",
            IconName::FileText,
            tr("home.starter.review.label", cx),
        ),
        (
            "starter-refactor",
            IconName::Frame,
            tr("home.starter.refactor.label", cx),
        ),
    ];

    let mut rows: Vec<AnyElement> = Vec::new();
    // 向上弹出时低频模板置于列表最顶部，高频附件/模式操作靠近底部 `+` 触发按钮。
    for group in [starters.as_slice(), modes.as_slice(), primary.as_slice()] {
        if !rows.is_empty() {
            rows.push(
                div()
                    .h(px(1.0))
                    .w_full()
                    .my(px(2.0))
                    .bg(t.line)
                    .into_any_element(),
            );
        }
        for (act, icon, label) in group {
            rows.push(plus_menu_row(
                act,
                icon.clone(),
                label.clone(),
                t,
                on_action.clone(),
            ));
        }
    }

    div()
        .id("comp-plus-popup")
        .debug_selector(|| "comp-plus-popup".into())
        .w(px(220.0))
        .max_h(px(380.0))
        .overflow_y_scrollbar()
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(rows)
        .into_any_element()
}

fn plus_menu_row<F>(
    act: &'static str,
    icon: IconName,
    label: String,
    t: &ZhuyeTheme,
    on_action: F,
) -> AnyElement
where
    F: Fn(&'static str, &mut Window, &mut App) + 'static,
{
    let hover = t.fill;
    let id = ElementId::from(SharedString::from(format!("plus-act-{act}")));
    named_debug_selector(
        div()
            .id(id.clone())
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(RADIUS_XS))
            .flex()
            .items_center()
            .gap(px(7.0))
            .text_size(px(t.fs_xs))
            .text_color(t.fg_2)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(move |_, window, cx| on_action(act, window, cx))
            .child(Icon::new(icon).size(px(12.0)).text_color(t.fg_3))
            .child(label),
        &id,
    )
    .into_any_element()
}
