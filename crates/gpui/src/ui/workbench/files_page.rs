//! 工作区全屏文件管理器 + 可编辑 `CodeViewerView` + Hunk 审查 + LSP 诊断视图。

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;
use zhuye_desktop_host::services::lsp::{LspDiagnostic, LspStatus};
use zhuye_desktop_host::services::search::FileSearchHit;

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::EditorStoreHandle;
use crate::ui::nav::NavController;
use crate::ui::primitives::{badge_pill, pill_btn, theme, tr};
use crate::ui::workbench::files_tree::{
    FilesSidebarCallbacks, FilesSidebarMode, FilesSidebarState, render_diagnostics_panel,
    render_files_sidebar,
};
use crate::widgets::code_diff::CodeViewerView;

/// 全屏工作区文件/编辑器/LSP 页面实体。
pub struct FilesPageView {
    search_input: Entity<InputState>,
    pub(super) mode: FilesSidebarMode,
    pub(super) bm25_enabled: bool,
    pub(super) entries: Vec<DirEntry>,
    collapsed_dirs: HashSet<String>,
    pub(super) search_hits: Vec<FileSearchHit>,
    pub(super) selected_path: Option<String>,
    pub(super) editor: Option<Entity<CodeViewerView>>,
    pub(super) read_only: bool,
    pub(super) loading: bool,
    pub(super) saving: bool,
    pub(super) lsp_status: Option<LspStatus>,
    pub(super) lsp_busy: bool,
    pub(super) lsp_error: Option<String>,
    pub(super) diagnostics: Vec<LspDiagnostic>,
    pub(super) error: Option<String>,
    pub(super) loaded_once: bool,
    pub(super) remote_mode: bool,
    pub(super) open_seq: u64,
    last_workspace_rev: u64,
}

impl FilesPageView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let nav = NavController::entity(cx);
        let initial_ws_rev = nav.read(cx).workspace_rev;
        cx.observe(&nav, |this, nav, cx| {
            let rev = nav.read(cx).workspace_rev;
            if rev != this.last_workspace_rev {
                this.last_workspace_rev = rev;
                this.selected_path = None;
                this.editor = None;
                this.search_hits.clear();
                this.refresh(cx);
            }
        })
        .detach();
        let ph = tr("files.filterPh", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.subscribe_in(
            &search_input,
            window,
            |this, ent, ev: &InputEvent, _, cx| {
                let val = ent.read(cx).value().to_string();
                if matches!(ev, InputEvent::PressEnter { .. }) && !val.trim().is_empty() {
                    this.run_search(val, cx);
                } else if val.trim().is_empty() && this.mode == FilesSidebarMode::Search {
                    this.mode = FilesSidebarMode::Tree;
                    this.search_hits.clear();
                    cx.notify();
                }
            },
        )
        .detach();
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("files.filterPh", cx);
            this.search_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();

        Self {
            search_input,
            mode: FilesSidebarMode::Tree,
            bm25_enabled: true,
            entries: Vec::new(),
            collapsed_dirs: HashSet::new(),
            search_hits: Vec::new(),
            selected_path: None,
            editor: None,
            read_only: false,
            loading: false,
            saving: false,
            lsp_status: None,
            lsp_busy: false,
            lsp_error: None,
            diagnostics: Vec::new(),
            error: None,
            loaded_once: false,
            remote_mode: cx
                .try_global::<HostRuntime>()
                .is_some_and(|h| h.agent.is_foreground_remote()),
            open_seq: 0,
            last_workspace_rev: initial_ws_rev,
        }
    }
}

impl Render for FilesPageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded_once {
            self.loaded_once = true;
            self.refresh(cx);
        }
        if let Some(rel_path) = NavController::take_pending_file(cx) {
            self.open_file(rel_path, window, cx);
        }
        let t = theme(cx);
        let lsp_enabled = self.lsp_status.as_ref().is_some_and(|s| s.enabled);
        let hunks_len = self
            .selected_path
            .as_ref()
            .and_then(|p| {
                cx.try_global::<EditorStoreHandle>()
                    .and_then(|h| h.0.read(cx).pending.get(p).map(|pf| pf.hunks.len()))
            })
            .unwrap_or(0);

        let (w1, w2, w3, w4) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let sidebar = render_files_sidebar(
            FilesSidebarState {
                mode: self.mode,
                bm25_enabled: self.bm25_enabled,
                search_input: &self.search_input,
                entries: &self.entries,
                collapsed_dirs: &self.collapsed_dirs,
                search_hits: &self.search_hits,
                selected_path: self.selected_path.as_deref(),
            },
            &t,
            cx,
            FilesSidebarCallbacks {
                on_toggle_bm25: Box::new(move |_, cx| {
                    let _ = w1.update(cx, |this, cx| {
                        this.bm25_enabled = !this.bm25_enabled;
                        cx.notify();
                    });
                }),
                on_refresh: Box::new(move |_, cx| {
                    let _ = w2.update(cx, |this, cx| this.refresh(cx));
                }),
                on_toggle_dir: Rc::new(move |dir, _, cx| {
                    let _ = w3.update(cx, |this, cx| {
                        if !this.collapsed_dirs.remove(&dir) {
                            this.collapsed_dirs.insert(dir);
                        }
                        cx.notify();
                    });
                }),
                on_open_file: Rc::new(move |p, w, cx| {
                    let _ = w4.update(cx, |this, cx| this.open_file(p, w, cx));
                }),
            },
        );

        div()
            .id("zhuye-files-page")
            .debug_selector(|| "zhuye-files-page".into())
            .size_full()
            .flex()
            .bg(t.bg)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .h(px(42.0))
                            .px(px(14.0))
                            .border_b_1()
                            .border_color(t.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        pill_btn(
                                            "files-back",
                                            tr("settingsPage.back", cx),
                                            false,
                                            &t,
                                        )
                                        .on_click(|_, _, cx| NavController::go_chat(cx)),
                                    )
                                    .when(self.remote_mode, |row| {
                                        row.child(badge_pill(
                                            tr("files.remoteRootBadge", cx),
                                            t.accent_soft,
                                            t.accent,
                                            &t,
                                        ))
                                    })
                                    .child(
                                        div().text_size(px(t.fs_sm)).text_color(t.fg_2).child(
                                            self.selected_path
                                                .clone()
                                                .unwrap_or_else(|| tr("files.selectPrompt", cx)),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(if self.remote_mode {
                                        badge_pill(
                                            tr("files.remoteLspUnsupported", cx),
                                            t.surface_2,
                                            t.fg_3,
                                            &t,
                                        )
                                    } else {
                                        pill_btn(
                                            "files-lsp-toggle",
                                            if self.lsp_busy {
                                                "LSP…"
                                            } else if lsp_enabled {
                                                "LSP On"
                                            } else {
                                                "LSP Off"
                                            },
                                            lsp_enabled,
                                            &t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_lsp(cx)))
                                        .into_any_element()
                                    })
                                    .when(self.selected_path.is_some() && !self.read_only, |el| {
                                        el.child(
                                            pill_btn(
                                                "files-save-btn",
                                                if self.saving {
                                                    tr("common.saving", cx)
                                                } else {
                                                    tr("common.save", cx)
                                                },
                                                true,
                                                &t,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.save_current(cx)),
                                            ),
                                        )
                                    }),
                            ),
                    )
                    .when_some(
                        self.error.clone().or_else(|| self.lsp_error.clone()),
                        |el, e| {
                            el.child(
                                div()
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .bg(t.danger_bg)
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.danger)
                                    .child(e),
                            )
                        },
                    )
                    .when(hunks_len > 0, |el| {
                        let sel_accept = self.selected_path.clone();
                        el.child(super::files_tree::render_pending_hunks_banner(
                            hunks_len,
                            &t,
                            cx,
                            cx.listener(|this, _, window, cx| this.reject_hunk(false, window, cx)),
                            cx.listener(|this, _, window, cx| this.reject_hunk(true, window, cx)),
                            move |_, _, cx| {
                                if let (Some(p), Some(eh)) = (
                                    sel_accept.as_ref(),
                                    cx.try_global::<EditorStoreHandle>().cloned(),
                                ) {
                                    eh.0.update(cx, |es, cx| es.accept_all(p, cx));
                                }
                            },
                        ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .p(px(12.0))
                            .overflow_hidden()
                            .when_some(self.editor.clone(), |el, ed| el.child(ed))
                            .when(self.editor.is_none(), |el| {
                                el.flex().items_center().justify_center().child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .text_color(t.fg_4)
                                        .child(tr("files.emptyHint", cx)),
                                )
                            }),
                    )
                    .when(!self.diagnostics.is_empty(), |el| {
                        el.child(render_diagnostics_panel(&self.diagnostics, &t))
                    }),
            )
    }
}
