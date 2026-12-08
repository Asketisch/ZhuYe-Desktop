//! 右侧检查器标签页视图（Overview 仪表盘 + Git 摘要）。

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatus};

use crate::app::HostRuntime;
use crate::stores::types::ServerRuntimeStatus;
use crate::stores::{AgentStoreHandle, InspectorTab, ShellUiHandle};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::harness::dock_tabs::render_usage_summary_card;
use crate::ui::harness::inspector_ctx::render_inspector_context_card;
use crate::ui::harness::inspector_ctx_data::CtxWindowData;
use crate::ui::harness::inspector_ctx_die::SiliconDieView;
use crate::ui::harness::inspector_ctx_extract::build_context_window_data;
use crate::ui::harness::inspector_ctx_map::InspectorCtxUiState;
use crate::ui::harness::inspector_git::{inspector_card, render_inspector_git_panel};
use crate::ui::harness::todo_capsule::render_todo_items_list;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr, tr_vars};

/// 检查器标签页视图（概览 + Git 独有摘要）。
pub struct InspectorView {
    git_status: Option<GitStatus>,
    git_log: Vec<GitLogEntry>,
    git_loading: bool,
    git_error: Option<String>,
    pub(crate) show_compaction_detail: bool,
    pub(crate) ctx_ui: InspectorCtxUiState,
    pub(crate) die_view: Entity<SiliconDieView>,
    cached_ctx_data: Option<CtxWindowData>,
}

impl InspectorView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let weak_self = cx.entity().downgrade();
        let die_view = cx.new(|_| SiliconDieView::new(weak_self));

        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |this, _, cx| {
                this.sync_ctx_and_die(cx);
                cx.notify();
            })
            .detach();
        }
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |this, _, cx| {
                this.sync_ctx_and_die(cx);
                cx.notify();
            })
            .detach();
        }
        let mut this = Self {
            git_status: None,
            git_log: Vec::new(),
            git_loading: false,
            git_error: None,
            show_compaction_detail: false,
            ctx_ui: InspectorCtxUiState::default(),
            die_view,
            cached_ctx_data: None,
        };
        this.sync_ctx_and_die(cx);
        this.refresh_git(cx);
        this
    }

    /// 按需在 Store/Shell 变更时重建 `CtxWindowData` 并同步至 3D 沙盘实体（免去悬停时全量克隆）。
    pub(crate) fn sync_ctx_and_die(&mut self, cx: &mut Context<Self>) {
        self.cached_ctx_data = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.clone())
            .and_then(|store| {
                let state = store.read(cx).state();
                let resolved_win = crate::stores::policy::resolve_app_context_window(state, "", cx);
                build_context_window_data(state, resolved_win, "")
            });
        let snap = self.cached_ctx_data.as_ref();
        let filter = self.ctx_ui.filter;
        let hover = self.ctx_ui.hover.clone();
        self.die_view.update(cx, |die, cx| {
            die.set_data(snap, cx);
            die.set_external_state(filter, hover, cx);
        });
    }

    /// 同步图例与列表悬停/筛选交互至 3D 沙盘子实体。
    pub(crate) fn sync_die_interaction(&mut self, cx: &mut Context<Self>) {
        let filter = self.ctx_ui.filter;
        let hover = self.ctx_ui.hover.clone();
        self.die_view.update(cx, |die, cx| {
            die.set_external_state(filter, hover, cx);
        });
    }

    pub fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.git_loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let res = host
                .spawn(async move {
                    let status = services::git::git_status(&agent)?;
                    let log = if status.is_repo {
                        services::git::git_log(&agent, Some(10)).unwrap_or_default()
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
        let (
            compactions,
            pending_approvals,
            pending_questions,
            pending_ask_user,
            pending_total,
            mcp_servers,
            lsp_servers,
            todo_widget,
            todo_title_key,
            last_error,
        ) = if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            let state = store.read(cx).state();
            let title_key = if !state.todos().is_empty() {
                "inspector.todoList"
            } else {
                "inspector.steps"
            };
            (
                state.compactions().clone(),
                state.pending_approvals().len(),
                state.pending_questions().len(),
                state.pending_ask_user().len(),
                state.blocking_takeover_count(),
                state.mcp_servers().to_vec(),
                state.lsp_servers().to_vec(),
                render_todo_items_list(state, t),
                title_key,
                state.last_error().map(str::to_owned),
            )
        } else {
            (
                Default::default(),
                0,
                0,
                0,
                0,
                Vec::new(),
                Vec::new(),
                None,
                "inspector.steps",
                None,
            )
        };

        let dock_width = cx
            .try_global::<ShellUiHandle>()
            .map(|h| h.0.read(cx).dock_width)
            .unwrap_or(440);
        let pal = t.ctx_palette();
        let ui_snapshot = self.ctx_ui.clone();
        let die_view = self.die_view.clone();
        let show_compaction_detail = self.show_compaction_detail;
        let ctx_card = render_inspector_context_card(
            self.cached_ctx_data.as_ref(),
            &compactions,
            show_compaction_detail,
            &ui_snapshot,
            &die_view,
            dock_width,
            t,
            &pal,
            cx,
        );

        let spills = cx
            .try_global::<HostRuntime>()
            .map(|h| services::plugins::list_session_spills(&h.agent))
            .unwrap_or_default();
        div()
            .id("insp-overview-scroll")
            .size_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(12.0))
            .child(ctx_card)
            .child(
                div()
                    .id("inspector-usage-card")
                    .debug_selector(|| "inspector-usage-card".into())
                    .child(
                        inspector_card(tr("nav.usage", cx), t)
                            .child(render_usage_summary_card(t, cx)),
                    ),
            )
            .when(!spills.is_empty(), |this| {
                this.child(
                    inspector_card(tr("inspector.spillsTitle", cx), t).child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(spills.into_iter().map(|s| {
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(t.fs_xs))
                                    .child(
                                        div()
                                            .text_color(t.fg_2)
                                            .child(format!("{} ({})", s.artifact_id, s.tool_name)),
                                    )
                                    .child(badge_pill(
                                        format!("{} B", s.total_bytes),
                                        t.surface_2,
                                        t.fg_3,
                                        t,
                                    ))
                            })),
                    ),
                )
            })
            .when(pending_total > 0, |this| {
                this.child(
                    inspector_card(tr("inspector.pendingTitle", cx), t).child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.warn)
                            .child(tr_vars(
                                "inspector.pendingSummary",
                                &[
                                    ("approvals", pending_approvals.to_string()),
                                    ("questions", pending_questions.to_string()),
                                    ("inputs", pending_ask_user.to_string()),
                                ],
                                cx,
                            )),
                    ),
                )
            })
            .child(inspector_card(tr("inspector.mcpLsp", cx), t).child(
                if mcp_servers.is_empty() && lsp_servers.is_empty() {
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
                        .children(mcp_servers.iter().map(|srv| {
                            server_row(
                                &srv.name,
                                srv.status == ServerRuntimeStatus::Ready,
                                srv.tool_count,
                                t,
                            )
                        }))
                        .children(lsp_servers.iter().map(|srv| {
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
            .when_some(todo_widget, |this, list| {
                let title = tr(todo_title_key, cx);
                this.child(
                    div()
                        .id("inspector-todo-card")
                        .debug_selector(|| "inspector-todo-card".into())
                        .child(inspector_card(title, t).child(list)),
                )
            })
            .when_some(last_error, |this, err| {
                this.child(
                    inspector_card(tr("shell.errorButton", cx), t)
                        .child(div().text_size(px(t.fs_sm)).text_color(t.danger).child(err))
                        .child(
                            pill_btn("inspector-clear-err", tr("common.clear", cx), false, t)
                                .on_click(|_, _, cx| {
                                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                        h.0.update(cx, |s, cx| s.clear_last_error(cx));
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
