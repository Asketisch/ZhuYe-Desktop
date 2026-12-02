//! 右侧检查器标签页视图（Overview 仪表盘 + Git 摘要）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatus};

use crate::app::HostRuntime;
use crate::stores::types::ServerRuntimeStatus;
use crate::stores::{AgentStoreHandle, InspectorTab, ShellUiHandle};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::dock_tabs::render_usage_summary_card;
use crate::ui::harness::inspector_git::{inspector_card, render_inspector_git_panel};
use crate::ui::harness::todo_capsule::render_todo_items_list;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{
    badge_pill, context_ring, format_compact_tokens, format_number, pill_btn, theme, tr, tr_vars,
};

/// 检查器标签页视图（概览 + Git 独有摘要）。
pub struct InspectorView {
    git_status: Option<GitStatus>,
    git_log: Vec<GitLogEntry>,
    git_loading: bool,
    git_error: Option<String>,
    show_compaction_detail: bool,
}

impl InspectorView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |_, _, cx| cx.notify()).detach();
        }
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |_, _, cx| cx.notify()).detach();
        }
        let mut this = Self {
            git_status: None,
            git_log: Vec::new(),
            git_loading: false,
            git_error: None,
            show_compaction_detail: false,
        };
        this.refresh_git(cx);
        this
    }

    pub fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.git_loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    let status = services::git::git_status()?;
                    let log = if status.is_repo {
                        services::git::git_log(Some(10)).unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    Ok::<_, zhuye_desktop_host::error::HostError>((status, log))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.git_loading = false;
                match res {
                    Ok(Ok((status, log))) => {
                        this.git_status = Some(status);
                        this.git_log = log;
                        this.git_error = None;
                    }
                    Ok(Err(e)) => this.git_error = Some(e.msg),
                    Err(e) => this.git_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_overview(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state.clone())
            .unwrap_or_default();

        let used_tokens = state
            .tokens
            .as_ref()
            .map(|tk| {
                if tk.last_call_input > 0 {
                    u64::from(tk.last_call_input)
                } else {
                    u64::from(tk.turn.input.saturating_add(tk.turn.output))
                }
            })
            .unwrap_or(0);
        let resolved_win = crate::stores::policy::resolve_app_context_window(&state, "", cx);
        let pct = resolved_win.and_then(|win| {
            (win > 0).then(|| ((used_tokens as f64 / win as f64) * 100.0).min(100.0) as f32)
        });
        let pending_total = state.pending_approvals.len()
            + state.pending_questions.len()
            + state.pending_ask_user.len()
            + state.pending_elicitations.len();
        let show_detail = self.show_compaction_detail;
        let fill_hover = t.fill;

        div()
            .id("insp-overview-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(12.0))
            .child(
                inspector_card(tr("inspector.contextGauge", cx), t)
                    .child(match pct {
                        None => div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_4)
                            .child(tr("inspector.contextEmpty", cx))
                            .into_any_element(),
                        Some(p) => {
                            let win = resolved_win.unwrap_or(0);
                            let win_u64 = u64::from(win);
                            let remaining = win_u64.saturating_sub(used_tokens);
                            let rem_pct = if win_u64 == 0 {
                                100u32.saturating_sub(p.round().clamp(0.0, 100.0) as u32)
                            } else {
                                ((remaining as f64 / win_u64 as f64) * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0) as u32
                            };
                            let rem_label = tr_vars(
                                "composer.contextRemaining",
                                &[
                                    ("remaining", format_compact_tokens(remaining)),
                                    ("pct", rem_pct.to_string()),
                                ],
                                cx,
                            );
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(context_ring("inspector-ctx-ring", p, t))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .items_end()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .id("inspector-ctx-remaining")
                                                        .debug_selector(|| {
                                                            "inspector-ctx-remaining".into()
                                                        })
                                                        .text_size(px(t.fs_xs))
                                                        .text_color(if p >= 80.0 {
                                                            t.warn
                                                        } else {
                                                            t.fg_2
                                                        })
                                                        .child(rem_label),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(t.fs_xs))
                                                        .text_color(t.fg_3)
                                                        .child(format!(
                                                            "{} / {}",
                                                            format_number(used_tokens),
                                                            format_number(win_u64)
                                                        )),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.0))
                                        .rounded(px(99.0))
                                        .bg(t.fill)
                                        .child(
                                            div()
                                                .h_full()
                                                .rounded(px(99.0))
                                                .w(gpui_kit::relative(p.clamp(2.0, 100.0) / 100.0))
                                                .bg(if p >= 80.0 { t.warn } else { t.accent }),
                                        ),
                                )
                                .when(p >= 80.0, |this| {
                                    this.child(
                                        div().text_size(px(t.fs_xs)).text_color(t.warn).child(
                                            tr_vars(
                                                "composer.contextNearFull",
                                                &[("pct", &format!("{}", p.round() as u32))],
                                                cx,
                                            ),
                                        ),
                                    )
                                })
                                .into_any_element()
                        }
                    })
                    .when(state.compactions.count > 0, |this| {
                        this.child(
                            div()
                                .id("inspector-compaction-toggle")
                                .mt(px(4.0))
                                .pt(px(6.0))
                                .border_t_1()
                                .border_color(t.line)
                                .cursor_pointer()
                                .hover(move |s| s.bg(fill_hover))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show_compaction_detail = !this.show_compaction_detail;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(t.fs_xs))
                                        .child(
                                            div()
                                                .text_color(t.fg_3)
                                                .child(tr("inspector.compactions", cx)),
                                        )
                                        .child(div().text_color(t.fg_2).child(format!(
                                            "{} (-{})",
                                            state.compactions.count,
                                            format_number(state.compactions.tokens_saved)
                                        ))),
                                )
                                .when(show_detail && state.compactions.last.is_some(), |el| {
                                    el.child(
                                        div()
                                            .mt(px(4.0))
                                            .text_size(px(t.fs_xs))
                                            .text_color(t.fg_4)
                                            .child(
                                                state.compactions.last.clone().unwrap_or_default(),
                                            ),
                                    )
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id("inspector-usage-card")
                    .debug_selector(|| "inspector-usage-card".into())
                    .child(
                        inspector_card(tr("nav.usage", cx), t)
                            .child(render_usage_summary_card(t, cx)),
                    ),
            )
            .when(pending_total > 0, |this| {
                this.child(
                    inspector_card(tr("inspector.pendingTitle", cx), t).child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.warn)
                            .child(tr_vars(
                                "inspector.pendingSummary",
                                &[
                                    ("approvals", state.pending_approvals.len().to_string()),
                                    ("questions", state.pending_questions.len().to_string()),
                                    ("inputs", state.pending_ask_user.len().to_string()),
                                ],
                                cx,
                            )),
                    ),
                )
            })
            .child(inspector_card(tr("inspector.mcpLsp", cx), t).child(
                if state.mcp_servers.is_empty() && state.lsp_servers.is_empty() {
                    div()
                        .text_size(px(t.fs_sm))
                        .text_color(t.fg_4)
                        .child(tr("common.none", cx))
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(state.mcp_servers.iter().map(|srv| {
                            server_row(
                                &srv.name,
                                srv.status == ServerRuntimeStatus::Ready,
                                srv.tool_count,
                                t,
                            )
                        }))
                        .children(state.lsp_servers.iter().map(|srv| {
                            server_row(
                                &srv.name,
                                srv.status == ServerRuntimeStatus::Ready,
                                srv.methods.len(),
                                t,
                            )
                        }))
                        .into_any_element()
                },
            ))
            .when_some(render_todo_items_list(&state, t), |this, list| {
                let title = if !state.todos.is_empty() {
                    tr("inspector.todoList", cx)
                } else {
                    tr("inspector.steps", cx)
                };
                this.child(
                    div()
                        .id("inspector-todo-card")
                        .debug_selector(|| "inspector-todo-card".into())
                        .child(inspector_card(title, t).child(list)),
                )
            })
            .when_some(state.last_error, |this, err| {
                this.child(
                    inspector_card(tr("shell.errorButton", cx), t)
                        .child(div().text_size(px(t.fs_sm)).text_color(t.danger).child(err))
                        .child(
                            pill_btn("inspector-clear-err", tr("common.clear", cx), false, t)
                                .on_click(|_, _, cx| {
                                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                        h.0.update(cx, |s, cx| {
                                            s.state.last_error = None;
                                            cx.notify();
                                        });
                                    }
                                }),
                        ),
                )
            })
    }
}

impl Render for InspectorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let tab = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).inspector_tab)
            .unwrap_or(InspectorTab::Overview);

        let weak = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        tab_chip(
                            "insp-tab-overview",
                            tr("inspector.tab.overview", cx),
                            tab == InspectorTab::Overview,
                            &t,
                        )
                        .on_click(|_, _, cx| {
                            ShellActions::set_inspector_tab(InspectorTab::Overview, cx)
                        }),
                    )
                    .child(
                        tab_chip(
                            "insp-tab-git",
                            tr("inspector.tab.git", cx),
                            tab == InspectorTab::Changes,
                            &t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            ShellActions::set_inspector_tab(InspectorTab::Changes, cx);
                            this.refresh_git(cx);
                        })),
                    ),
            )
            .child(div().flex_1().overflow_hidden().child(match tab {
                InspectorTab::Changes => render_inspector_git_panel(
                    self.git_status.as_ref(),
                    &self.git_log,
                    self.git_loading,
                    self.git_error.as_deref(),
                    &t,
                    cx,
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.refresh_git(cx));
                    },
                ),
                _ => self.render_overview(&t, cx).into_any_element(),
            }))
    }
}

fn server_row(name: &str, ok: bool, count: usize, t: &ZhuyeTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(t.fs_sm))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().w(px(6.0)).h(px(6.0)).rounded(px(99.0)).bg(if ok {
                    t.ok
                } else {
                    t.danger
                }))
                .child(div().text_color(t.fg_2).child(name.to_string())),
        )
        .child(badge_pill(count.to_string(), t.fill, t.fg_3, t))
}

fn tab_chip(
    id: &'static str,
    label: String,
    active: bool,
    t: &ZhuyeTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let hover = t.fill;
    div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(RADIUS_SM))
        .bg(if active {
            t.accent_soft
        } else {
            t.bg.opacity(0.0)
        })
        .text_color(if active { t.accent } else { t.fg_3 })
        .text_size(px(t.fs_sm))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}
