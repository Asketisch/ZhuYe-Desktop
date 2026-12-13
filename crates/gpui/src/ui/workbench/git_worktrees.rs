//! Git Worktree（隔离工作树）与 GitHub Pull Request 列表面板（供 `GitPageView` 复用）。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::git::{BranchInfo, GhPullRequest, WorktreeInfo};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, danger_btn, pill_btn, theme, tr, tr_vars};

/// Git Worktrees 与 PR 子面板。
pub struct GitWorktreeSection {
    wt_name: Entity<InputState>,
    worktrees: Vec<WorktreeInfo>,
    prs: Vec<GhPullRequest>,
    busy: bool,
    loaded: bool,
    error: Option<String>,
    last_workspace_rev: u64,
}

impl GitWorktreeSection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let initial_ws_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.refresh(cx);
            }
        })
        .detach();
        let wt_ph = tr("git.worktreePh", cx);
        let wt_name = cx.new(|cx| InputState::new(window, cx).placeholder(wt_ph));
        cx.subscribe_in(&wt_name, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.create_worktree(cx);
            }
        })
        .detach();
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("git.worktreePh", cx);
            this.wt_name
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();

        Self {
            wt_name,
            worktrees: Vec::new(),
            prs: Vec::new(),
            busy: false,
            loaded: false,
            error: None,
            last_workspace_rev: initial_ws_rev,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let res = host
                .spawn(async move {
                    let wt = services::git::list_worktrees_async(&agent)
                        .await
                        .unwrap_or_default();
                    let pr = services::git::gh_pr_list_async(&agent, Some(20)).await;
                    (wt, pr)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.loaded = true;
                if let Ok((wt, pr)) = res {
                    this.worktrees = wt;
                    match pr {
                        Ok(list) => {
                            this.prs = list;
                            this.error = None;
                        }
                        Err(e) => this.error = Some(e.msg),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn create_worktree(&mut self, cx: &mut Context<Self>) {
        let name = self.wt_name.read(cx).value().to_string();
        if name.trim().is_empty() || self.busy {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::git::create_worktree_async(&agent, name.trim(), None, None).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_worktree(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .spawn_agent(|agent| async move {
                    services::git::remove_worktree_async(&agent, &path, false).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    fn prune_worktrees(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .spawn_agent(
                    |agent| async move { services::git::prune_worktrees_async(&agent).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    fn open_worktree_workspace(&self, path: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let is_remote = host.agent.is_foreground_remote();
        cx.spawn(async move |_, cx| {
            if is_remote {
                let target_path = path.clone();
                let res = host
                    .spawn_agent(|agent| async move {
                        let sessions = services::connect::list_remote_sessions(&agent).await;
                        let Some(fg) = sessions.into_iter().find(|s| s.is_foreground) else {
                            return Err(zhuye_desktop_host::HostError {
                                msg: "未找到前台远程 SSH 会话".into(),
                            });
                        };
                        services::connect::remote_switch_cwd(&agent, &fg.sid, target_path).await
                    })
                    .await;
                cx.update(|cx| match res {
                    Ok(Ok(())) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                let msg = tr_vars("git.remoteSwitchedCwd", &[("cwd", path)], cx);
                                s.push_toast(ToastKind::Success, msg, cx);
                            });
                        }
                        NavController::notify_workspace_changed(cx);
                    }
                    Ok(Err(e)) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| s.push_toast(ToastKind::Error, e.msg, cx));
                        }
                    }
                    Err(_) => {}
                });
                return;
            }
            let res = host
                .spawn_agent(|agent| async move {
                    services::workspaces::set_workspace(&agent, path, Some(true)).await
                })
                .await;
            cx.update(|cx| {
                if let Ok(Err(e)) = res
                    && let Some(h) = cx.try_global::<AgentStoreHandle>().cloned()
                {
                    h.0.update(cx, |s, cx| {
                        s.push_toast(ToastKind::Error, e.msg, cx);
                    });
                } else {
                    NavController::refresh_sessions_and_workspaces(cx);
                }
            });
        })
        .detach();
    }
}

impl Render for GitWorktreeSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.loaded = true;
            self.refresh(cx);
        }
        let t = theme(cx);
        div()
            .id("git-worktrees-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(t.fs_md))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(tr("git.worktrees", cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        pill_btn("wt-prune", tr("common.prune", cx), false, &t)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.prune_worktrees(cx);
                                            })),
                                    )
                                    .child(
                                        pill_btn("wt-refresh", tr("common.refresh", cx), false, &t)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.refresh(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.wt_name)))
                            .child(
                                pill_btn("wt-add", tr("common.create", cx), true, &t).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.create_worktree(cx);
                                    }),
                                ),
                            ),
                    )
                    .children(self.worktrees.iter().enumerate().map(|(i, wt)| {
                        let p1 = wt.path.clone();
                        let p2 = wt.path.clone();
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.bg)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(t.fs_sm))
                                            .text_color(t.fg)
                                            .child(if wt.branch.is_empty() {
                                                wt.head.chars().take(8).collect::<String>()
                                            } else {
                                                wt.branch.clone()
                                            })
                                            .when(wt.dirty, |el| {
                                                el.child(badge_pill(
                                                    tr("git.worktrees.dirty", cx),
                                                    t.warn_bg,
                                                    t.warn,
                                                    &t,
                                                ))
                                            })
                                            .when(wt.stranded, |el| {
                                                el.child(badge_pill(
                                                    tr("git.worktrees.stranded", cx),
                                                    t.danger_bg,
                                                    t.danger,
                                                    &t,
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_4)
                                            .truncate()
                                            .child(wt.path.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        pill_btn(
                                            format!("wt-open-{i}"),
                                            tr("common.open", cx),
                                            false,
                                            &t,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.open_worktree_workspace(p1.clone(), cx);
                                            }),
                                        ),
                                    )
                                    .when(wt.isolated, |el| {
                                        el.child(
                                            danger_btn(
                                                format!("wt-rm-{i}"),
                                                tr("common.delete", cx),
                                                &t,
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.remove_worktree(p2.clone(), cx);
                                                }),
                                            ),
                                        )
                                    }),
                            )
                    })),
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(t.fs_md))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(tr("git.pullRequests", cx)),
                    )
                    .when_some(self.error.clone(), |el, e| {
                        el.child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(e))
                    })
                    .children(self.prs.iter().map(|pr| {
                        let url = pr.url.clone();
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_SM))
                            .bg(t.bg)
                            .border_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(t.fs_sm))
                                            .text_color(t.fg)
                                            .child(format!("#{} {}", pr.number, pr.title)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_4)
                                            .child(format!("{} · {}", pr.head_ref, pr.author)),
                                    ),
                            )
                            .child(
                                pill_btn(format!("pr-open-{}", pr.number), "GitHub", false, &t)
                                    .on_click(move |_, _, cx| {
                                        crate::os::open_safe_external_url(&url, cx);
                                    }),
                            )
                    })),
            )
    }
}

/// 渲染 Git 分支快速切换弹出浮层（从 `git_page.rs` 拆出，守 500 行预算）。
pub(crate) fn render_branch_menu<FPick>(
    branches: &[BranchInfo],
    t: &ZhuyeTheme,
    on_pick: FPick,
) -> AnyElement
where
    FPick: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let fill = t.fill;
    div()
        .absolute()
        .top(px(44.0))
        .left(px(80.0))
        .w(px(220.0))
        .max_h(px(260.0))
        .overflow_y_scrollbar()
        .p(px(6.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(branches.iter().enumerate().map(|(i, br)| {
            let name = br.name.clone();
            let cb = on_pick.clone();
            div()
                .id(gpui_kit::SharedString::from(format!("git-br-{i}")))
                .px(px(8.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .cursor_pointer()
                .hover(move |s| s.bg(fill))
                .on_click(move |_, w, cx| cb(name.clone(), w, cx))
                .text_size(px(t.fs_xs))
                .text_color(if br.current { t.accent } else { t.fg_2 })
                .child(if br.current {
                    format!("✓ {}", br.name)
                } else {
                    br.name.clone()
                })
        }))
        .into_any_element()
}
