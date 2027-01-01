//! 右侧检查器标签页视图（Overview 仪表盘 + Git 摘要）。

#[cfg(all(test, feature = "test-support"))]
mod context_ring_tests;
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
pub mod inspector_git;
mod render;

use std::collections::{HashMap, HashSet};

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::git::{GitLogEntry, GitStatus};

use crate::app::HostRuntime;
use crate::stores::types::ServerRuntimeStatus;
use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::harness::dock_tabs::render_usage_summary_card;
use crate::ui::harness::inspector_ctx::render_inspector_context_card;
use crate::ui::harness::inspector_ctx_data::CtxWindowData;
use crate::ui::harness::inspector_ctx_die::SiliconDieView;
use crate::ui::harness::inspector_ctx_extract::{CtxSyncSig, build_context_window_data};
use crate::ui::harness::inspector_ctx_map::InspectorCtxUiState;
use crate::ui::harness::inspector_git::{
    inspector_card, prepare_expanded_diffs, server_row, spawn_refresh_git,
};
use crate::ui::harness::todo_capsule::render_todo_items_list;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};
use crate::widgets::code_diff::DiffFileSection;

/// 检查器标签页视图（概览 + Git 独有摘要）。
pub struct InspectorView {
    pub(crate) git_status: Option<GitStatus>,
    pub(crate) git_log: Vec<GitLogEntry>,
    pub(crate) git_diff_sections: HashMap<String, DiffFileSection>,
    pub(crate) expanded_git_files: HashSet<String>,
    pub(crate) git_loading: bool,
    pub(crate) git_error: Option<String>,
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
    /// 最近一次对齐过的激活工作区路径；会话列表刷新也会抬升 `workspace_rev`，路径未变时不得清空 Git。
    last_git_workspace: Option<String>,
}

/// 比较两个可选工作区路径：字符串相同，或 `same_path` 判定为同一目录。
fn same_optional_workspace(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b || crate::ui::workspace_tokens::path_str_eq(a, b),
        _ => false,
    }
}

pub(super) fn is_inspector_visible(cx: &gpui_kit::App) -> bool {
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
            let current_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
            // 修复原因/依据：`finish_workspace_switch_result` 会经 `refresh_sessions_and_workspaces`
            // 抬升 `workspace_rev`，即便工作区路径未变。若此时清空 Git，检查器变更列表会在
            // 慢宿主（实测 macOS CI）上被二次拉取拖过短等待窗口。路径未变则保留已加载/在途结果。
            if same_optional_workspace(this.last_git_workspace.as_deref(), current_ws.as_deref()) {
                if is_inspector_visible(cx) && this.git_status.is_none() && !this.git_loading {
                    this.git_loaded = true;
                    this.refresh_git(cx);
                }
                return;
            }
            this.last_git_workspace = current_ws;
            this.git_status = None;
            this.git_log.clear();
            this.git_diff_sections.clear();
            this.expanded_git_files.clear();
            this.git_error = None;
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
            git_diff_sections: HashMap::new(),
            expanded_git_files: HashSet::new(),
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
            last_git_workspace: crate::ui::workspace_tokens::active_workspace_path(cx),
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

    pub fn toggle_git_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.expanded_git_files.remove(path) {
            self.expanded_git_files.insert(path.to_string());
        }
        cx.notify();
    }

    pub(crate) fn prepare_git_diff_states(
        &mut self,
        cx: &mut Context<Self>,
    ) -> HashMap<String, (gpui_kit::Entity<gpui_kit::component::diff::DiffState>, f32)> {
        prepare_expanded_diffs(&mut self.git_diff_sections, &self.expanded_git_files, cx)
    }

    pub fn refresh_git(&mut self, cx: &mut Context<Self>) {
        spawn_refresh_git(self, cx);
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
            .map(|h| zhuye_desktop_host::services::plugins::list_session_spills(&h.agent))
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
