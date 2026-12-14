//! 右侧检查器标签页视图（Overview 仪表盘 + Git 摘要）。

pub mod inspector_git;
pub mod inspector_ctx;
pub mod inspector_ctx_contents;
pub mod inspector_ctx_data;
pub mod inspector_ctx_die;
pub mod inspector_ctx_die_data;
pub(super) mod inspector_ctx_die_hud;
pub mod inspector_ctx_die_math;
pub(super) mod inspector_ctx_die_paint;
#[cfg(all(test, feature = "test-support"))]
mod inspector_ctx_die_tests;
pub mod inspector_ctx_extract;
pub mod inspector_ctx_kpis;
pub mod inspector_ctx_layout;
pub mod inspector_ctx_legend;
pub mod inspector_ctx_map;
#[cfg(all(test, feature = "test-support"))]
mod inspector_ctx_tests;
pub mod inspector_ctx_turns;
pub mod inspector_ctx_waffle;
#[cfg(all(test, feature = "test-support"))]
mod context_ring_tests;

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
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::dock_tabs::render_usage_summary_card;
use crate::ui::harness::inspector_ctx::render_inspector_context_card;
use crate::ui::harness::inspector_ctx_data::CtxWindowData;
use crate::ui::harness::inspector_ctx_die::SiliconDieView;
use crate::ui::harness::inspector_ctx_extract::{CtxSyncSig, build_context_window_data};
use crate::ui::harness::inspector_ctx_map::InspectorCtxUiState;
use crate::ui::harness::inspector_git::{
    inspector_card, render_inspector_git_panel, server_row, tab_chip,
};
use crate::ui::harness::todo_capsule::render_todo_items_list;
use crate::ui::nav::{NavController, ShellActions};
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
    ctx_dirty: bool,
    git_loaded: bool,
    last_ctx_sync: Option<std::time::Instant>,
    last_ctx_sig: Option<CtxSyncSig>,
    ctx_flush_scheduled: bool,
    last_workspace_rev: u64,
}

fn is_inspector_visible(cx: &gpui_kit::App) -> bool {
    cx.try_global::<ShellUiHandle>().is_none_or(|h| {
        let sh = h.0.read(cx);
        sh.dock_open
            && sh
                .open_tabs
                .iter()
                .find(|t| t.id == sh.active_tab_id)
                .is_some_and(|t| {
                    matches!(
                        t.kind,
                        crate::stores::DockTabKind::Inspector | crate::stores::DockTabKind::Usage
                    )
                })
    })
}

impl InspectorView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let weak_self = cx.entity().downgrade();
        let die_view = cx.new(|_| SiliconDieView::new(weak_self));

        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |this, store, cx| {
                // 检查器不可见时延迟到打开时再同步；纯流式文本 delta 零开销跳过，仅条目增量节流至 4Hz。
                if !is_inspector_visible(cx) {
                    this.ctx_dirty = true;
                    return;
                }
                let sig = CtxSyncSig::capture(store.read(cx).state());
                if this.last_ctx_sig == Some(sig) && !this.ctx_dirty {
                    return;
                }
                let can_throttle = this
                    .last_ctx_sig
                    .is_some_and(|prev| sig.only_streaming_items_changed(prev))
                    && this
                        .last_ctx_sync
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250));
                if can_throttle {
                    this.ctx_dirty = true;
                    this.schedule_ctx_flush(cx);
                    return;
                }
                this.ctx_dirty = false;
                this.last_ctx_sig = Some(sig);
                this.last_ctx_sync = Some(std::time::Instant::now());
                this.sync_ctx_and_die(cx);
                cx.notify();
            })
            .detach();
        }
        if let Some(shell) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell, |this, _, cx| {
                if !is_inspector_visible(cx) {
                    return;
                }
                if this.ctx_dirty {
                    this.ctx_dirty = false;
                    this.last_ctx_sync = Some(std::time::Instant::now());
                    this.sync_ctx_and_die(cx);
                }
                if !this.git_loaded {
                    this.git_loaded = true;
                    this.refresh_git(cx);
                }
                cx.notify();
            })
            .detach();
        }
        let nav = NavController::entity(cx);
        let initial_ws_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev == this.last_workspace_rev {
                return;
            }
            this.last_workspace_rev = rev;
            this.git_loaded = is_inspector_visible(cx);
            if this.git_loaded {
                this.refresh_git(cx);
            }
        })
        .detach();
        let visible_now = is_inspector_visible(cx);
        let initial_sig = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| CtxSyncSig::capture(h.0.read(cx).state()));
        let mut this = Self {
            git_status: None,
            git_log: Vec::new(),
            git_loading: false,
            git_error: None,
            show_compaction_detail: false,
            ctx_ui: InspectorCtxUiState::default(),
            die_view,
            cached_ctx_data: None,
            ctx_dirty: !visible_now,
            git_loaded: visible_now,
            last_ctx_sync: None,
            last_ctx_sig: initial_sig,
            ctx_flush_scheduled: false,
            last_workspace_rev: initial_ws_rev,
        };
        if visible_now {
            this.last_ctx_sync = Some(std::time::Instant::now());
            this.sync_ctx_and_die(cx);
            this.refresh_git(cx);
        }
        this
    }

    fn schedule_ctx_flush(&mut self, cx: &mut Context<Self>) {
        if self.ctx_flush_scheduled {
            return;
        }
        self.ctx_flush_scheduled = true;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.ctx_flush_scheduled = false;
                if this.ctx_dirty && is_inspector_visible(cx) {
                    this.ctx_dirty = false;
                    this.last_ctx_sync = Some(std::time::Instant::now());
                    this.sync_ctx_and_die(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 按需在 Store/Shell 变更时重建 `CtxWindowData` 并同步至 3D 沙盘实体（免去悬停时全量克隆）。
    pub(crate) fn sync_ctx_and_die(&mut self, cx: &mut Context<Self>) {
        self.cached_ctx_data = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| h.0.clone())
            .and_then(|store| {
                let state = store.read(cx).state();
                self.last_ctx_sig = Some(CtxSyncSig::capture(state));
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
                    let status = services::git::git_status_async(&agent).await?;
                    let log = if status.is_repo {
                        services::git::git_log_async(&agent, Some(10))
                            .await
                            .unwrap_or_default()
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
                InspectorTab::Overview => self.render_overview(&t, cx).into_any_element(),
            }))
    }
}
