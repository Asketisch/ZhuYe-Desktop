//! 全屏 Git 工作流视图：Working / Staged / Commits / Worktrees & PR + Diff 审查 + 暂存/提交。

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::git::{BranchInfo, GitLogEntry, GitStatus};

use crate::i18n::I18nState;
use crate::ui::nav::NavController;
use crate::ui::primitives::{pill_btn, theme, tr};
use crate::ui::workbench::git_changes::{
    GitChangesCallbacks, GitChangesState, render_git_changes_sidebar,
};
use crate::ui::workbench::git_worktrees::{GitWorktreeSection, render_branch_menu};
use crate::widgets::code_diff::DiffViewerView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GitViewTab {
    Working,
    Staged,
    Log,
    Worktrees,
}

/// 全屏 Git 页面实体。
pub struct GitPageView {
    pub(super) tab: GitViewTab,
    pub(super) status: Option<GitStatus>,
    pub(super) log: Vec<GitLogEntry>,
    pub(super) branches: Vec<BranchInfo>,
    pub(super) selected: HashSet<String>,
    pub(super) commit_input: Entity<InputState>,
    pub(super) diff_viewer: Entity<DiffViewerView>,
    worktrees_view: Entity<GitWorktreeSection>,
    pub(super) branch_menu_open: bool,
    pub(super) loading: bool,
    pub(super) mutating: bool,
    pub(super) error: Option<String>,
    pub(super) loaded_once: bool,
    last_workspace_rev: u64,
}

impl GitPageView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let initial_ws_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.selected.clear();
                this.refresh(cx);
            }
        })
        .detach();
        let ph = tr("git.commitPlaceholder", cx);
        let commit_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("git.commitPlaceholder", cx);
            this.commit_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &commit_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.commit(window, cx);
                }
            },
        )
        .detach();
        let no_diff = tr("git.noDiff", cx);
        let diff_viewer = cx.new(|cx| DiffViewerView::new("", None, false, no_diff, cx));
        let worktrees_view = cx.new(|cx| GitWorktreeSection::new(window, cx));
        Self {
            tab: GitViewTab::Working,
            status: None,
            log: Vec::new(),
            branches: Vec::new(),
            selected: HashSet::new(),
            commit_input,
            diff_viewer,
            worktrees_view,
            branch_menu_open: false,
            loading: false,
            mutating: false,
            error: None,
            loaded_once: false,
            last_workspace_rev: initial_ws_rev,
        }
    }
}

impl Render for GitPageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if NavController::take_pending_git_worktrees(cx) {
            self.tab = GitViewTab::Worktrees;
            self.loaded_once = false;
        }
        if !self.loaded_once {
            self.loaded_once = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        let branch = self
            .status
            .as_ref()
            .and_then(|s| s.branch.clone())
            .unwrap_or_else(|| "HEAD".into());
        let list_entries: Vec<_> = self
            .status
            .as_ref()
            .map(|s| {
                s.entries
                    .iter()
                    .filter(|e| {
                        if self.tab == GitViewTab::Staged {
                            e.staged
                        } else {
                            !e.staged || e.status.chars().nth(1).is_some_and(|c| c != ' ')
                        }
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        div()
            .id("zhuye-git-page")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .child(
                div()
                    .h(px(44.0))
                    .px(px(14.0))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.surface)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                pill_btn("git-back", tr("settingsPage.back", cx), false, &t)
                                    .on_click(|_, _, cx| NavController::go_chat(cx)),
                            )
                            .child(
                                pill_btn("git-branch-pick", format!("git:{branch}"), false, &t)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.branch_menu_open = !this.branch_menu_open;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                pill_btn(
                                    "git-tab-work",
                                    tr("git.working", cx),
                                    self.tab == GitViewTab::Working,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = GitViewTab::Working;
                                        this.refresh(cx);
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "git-tab-staged",
                                    tr("git.staged", cx),
                                    self.tab == GitViewTab::Staged,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = GitViewTab::Staged;
                                        this.refresh(cx);
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "git-tab-log",
                                    tr("git.commitsTab", cx),
                                    self.tab == GitViewTab::Log,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = GitViewTab::Log;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill_btn(
                                    "git-tab-wt",
                                    tr("git.worktrees", cx),
                                    self.tab == GitViewTab::Worktrees,
                                    &t,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tab = GitViewTab::Worktrees;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        pill_btn(
                            "git-refresh",
                            if self.loading {
                                tr("common.loading", cx)
                            } else {
                                tr("common.refresh", cx)
                            },
                            false,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
            .when_some(self.error.clone(), |el, e| {
                el.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .bg(t.danger_bg)
                        .text_size(px(t.fs_xs))
                        .text_color(t.danger)
                        .child(e),
                )
            })
            .child(if self.tab == GitViewTab::Worktrees {
                div()
                    .flex_1()
                    .overflow_hidden()
                    .child(self.worktrees_view.clone())
                    .into_any_element()
            } else if self.status.as_ref().is_some_and(|s| !s.is_repo) {
                div()
                    .id("git-not-repo")
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .p(px(24.0))
                    .child(
                        div()
                            .text_size(px(t.fs_md))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg_2)
                            .child(tr("git.notRepo", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(tr("git.notRepoDesc", cx)),
                    )
                    .into_any_element()
            } else {
                let (w1, w2, w3) = (
                    cx.entity().downgrade(),
                    cx.entity().downgrade(),
                    cx.entity().downgrade(),
                );
                let sidebar = render_git_changes_sidebar(
                    GitChangesState {
                        tab: self.tab,
                        entries: list_entries,
                        log: &self.log,
                        selected: &self.selected,
                        commit_input: &self.commit_input,
                    },
                    &t,
                    cx,
                    GitChangesCallbacks {
                        on_stage_or_unstage: Box::new(move |_, cx| {
                            let _ = w1.update(cx, |this, cx| this.stage_or_unstage(cx));
                        }),
                        on_toggle_select: Rc::new(move |p, _, cx| {
                            let _ = w2.update(cx, |this, cx| {
                                if !this.selected.remove(&p) {
                                    this.selected.insert(p);
                                }
                                cx.notify();
                            });
                        }),
                        on_commit: Box::new(move |w, cx| {
                            let _ = w3.update(cx, |this, cx| this.commit(w, cx));
                        }),
                    },
                );
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    .child(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .p(px(12.0))
                            .overflow_hidden()
                            .child(self.diff_viewer.clone()),
                    )
                    .into_any_element()
            })
            .when(self.branch_menu_open, |el| {
                let weak = cx.entity().downgrade();
                el.child(render_branch_menu(&self.branches, &t, move |br, _, cx| {
                    let _ = weak.update(cx, |this, cx| this.switch_branch(br, cx));
                }))
            })
    }
}
