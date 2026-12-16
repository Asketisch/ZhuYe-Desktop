//! Git 左侧变更文件列表 / 提交历史与 Commit 输入面板渲染（从 `git_page.rs` 拆出，守 500 行预算）。

use std::collections::HashSet;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatusEntry};

use crate::theme::tokens::{RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{TargetUiCallback, UnitUiCallback, badge_pill, pill_btn, tr, tr_vars};
use crate::ui::workbench::git_page::GitViewTab;

/// Git 变更侧栏只读渲染状态包。
pub(super) struct GitChangesState<'a> {
    pub tab: GitViewTab,
    pub entries: Vec<GitStatusEntry>,
    pub log: &'a [GitLogEntry],
    pub selected: &'a HashSet<String>,
    pub commit_input: &'a Entity<InputState>,
}

/// Git 变更侧栏事件闭包集合。
pub(super) struct GitChangesCallbacks {
    pub on_stage_or_unstage: UnitUiCallback,
    pub on_toggle_select: TargetUiCallback,
    pub on_commit: UnitUiCallback,
}

/// 渲染 Git 左侧栏（Working / Staged 文件列表、Commits 历史或底部 Commit 输入区）。
pub(super) fn render_git_changes_sidebar(
    state: GitChangesState<'_>,
    t: &ZhuyeTheme,
    cx: &App,
    cb: GitChangesCallbacks,
) -> AnyElement {
    let GitChangesState {
        tab,
        entries,
        log,
        selected,
        commit_input,
    } = state;
    let GitChangesCallbacks {
        on_stage_or_unstage,
        on_toggle_select,
        on_commit,
    } = cb;
    let fill = t.fill;

    div()
        .w(px(320.0))
        .h_full()
        .border_r_1()
        .border_color(t.line)
        .bg(t.bg_2)
        .flex()
        .flex_col()
        .when(tab != GitViewTab::Log, |el| {
            let action_label = if tab == GitViewTab::Staged {
                tr("git.unstage", cx)
            } else {
                tr("git.stage", cx)
            };
            el.child(
                div()
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr_vars(
                                "workbench.files.count",
                                &[("count", entries.len().to_string())],
                                cx,
                            )),
                    )
                    .child(
                        pill_btn("git-stage-btn", action_label, !selected.is_empty(), t)
                            .on_click(move |_, w, cx| on_stage_or_unstage(w, cx)),
                    ),
            )
        })
        .child(
            div()
                .id("git-list-scroll")
                .flex_1()
                .overflow_y_scrollbar()
                .p(px(8.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when(tab != GitViewTab::Log, |s| {
                    s.children(entries.into_iter().enumerate().map(|(i, e)| {
                        let sel = selected.contains(&e.path);
                        let p = e.path.clone();
                        let toggle = on_toggle_select.clone();
                        div()
                            .id(gpui_kit::SharedString::from(format!("git-ent-{i}")))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(RADIUS_XS))
                            .bg(if sel { t.accent_soft } else { t.bg_2 })
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill))
                            .on_click(move |_, w, cx| toggle(p.clone(), w, cx))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(t.fs_xs))
                            .child(badge_pill(&e.status, t.surface_2, t.accent, t))
                            .child(div().flex_1().truncate().text_color(t.fg_2).child(e.path))
                            .when(e.added > 0 || e.removed > 0, |row| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .px(px(4.0))
                                                .py(px(1.0))
                                                .rounded(px(RADIUS_XS))
                                                .bg(t.diff_add_bg)
                                                .text_color(t.diff_add_fg)
                                                .child(format!("+{}", e.added)),
                                        )
                                        .child(
                                            div()
                                                .px(px(4.0))
                                                .py(px(1.0))
                                                .rounded(px(RADIUS_XS))
                                                .bg(t.diff_del_bg)
                                                .text_color(t.diff_del_fg)
                                                .child(format!("−{}", e.removed)),
                                        ),
                                )
                            })
                    }))
                })
                .when(tab == GitViewTab::Log, |s| {
                    s.children(log.iter().map(|c| {
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg)
                                    .child(c.subject.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.fg_4)
                                    .child(format!("{} · {}", c.short_hash, c.author)),
                            )
                    }))
                }),
        )
        .when(
            tab == GitViewTab::Working || tab == GitViewTab::Staged,
            |el| {
                el.child(
                    div()
                        .p(px(10.0))
                        .border_t_1()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(Input::new(commit_input))
                        .child(
                            pill_btn("git-commit-btn", tr("git.commit", cx), true, t)
                                .on_click(move |_, w, cx| on_commit(w, cx)),
                        ),
                )
            },
        )
        .into_any_element()
}
