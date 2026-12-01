//! 检查器 Git 摘要标签页渲染辅助函数。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatus};

use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

/// 渲染检查器内部「Git」分栏内容（分支 / 变更条目 / 最近提交）。
pub(crate) fn render_inspector_git_panel<F>(
    status: Option<&GitStatus>,
    log: &[GitLogEntry],
    loading: bool,
    error: Option<&str>,
    t: &ZhuyeTheme,
    cx: &App,
    on_refresh: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    div()
        .id("insp-git-scroll")
        .size_full()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(match status {
                            Some(st) if st.is_repo => format!(
                                "{}{}",
                                st.branch.clone().unwrap_or_else(|| "HEAD".to_string()),
                                if st.ahead + st.behind > 0 {
                                    format!("  ↑{} ↓{}", st.ahead, st.behind)
                                } else {
                                    String::new()
                                }
                            ),
                            _ => tr("git.notRepo", cx),
                        }),
                )
                .child(
                    pill_btn(
                        "inspector-git-refresh",
                        if loading { "..." } else { "↻" },
                        false,
                        t,
                    )
                    .on_click(move |_, window, cx| on_refresh(window, cx)),
                ),
        )
        .when_some(error.map(str::to_string), |this, err| {
            this.child(div().text_size(px(t.fs_sm)).text_color(t.danger).child(err))
        })
        .when_some(status.cloned(), |this, st| {
            this.when(st.is_repo, |el| {
                el.child(
                    inspector_card(
                        tr_vars(
                            "inspector.git.changesCount",
                            &[("count", st.entries.len().to_string())],
                            cx,
                        ),
                        t,
                    )
                    .child(if st.entries.is_empty() {
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_4)
                            .child(tr("git.clean", cx))
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .children(st.entries.iter().take(40).map(|entry| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(t.fs_xs))
                                    .child(badge_pill(
                                        entry.status.clone(),
                                        if entry.staged { t.ok_bg } else { t.fill },
                                        if entry.staged { t.ok } else { t.fg_2 },
                                        t,
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .text_color(t.fg_2)
                                            .child(entry.path.clone()),
                                    )
                            }))
                            .into_any_element()
                    }),
                )
            })
        })
        .when(!log.is_empty(), |this| {
            this.child(
                inspector_card(tr("inspector.git.recentCommits", cx), t).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(log.iter().map(|entry| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_xs))
                                .child(badge_pill(entry.short_hash.clone(), t.fill, t.accent, t))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .text_color(t.fg_2)
                                        .child(entry.subject.clone()),
                                )
                        })),
                ),
            )
        })
        .into_any_element()
}

pub(crate) fn inspector_card(title: impl Into<String>, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .child(
            div()
                .text_size(px(t.fs_xs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg_3)
                .child(title.into()),
        )
}
