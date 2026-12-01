//! 工作区文件页异步服务操作（目录加载、BM25 搜索、文件读写、LSP 诊断与 Hunk 裁决）。

use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::search::SearchRank;

use crate::app::HostRuntime;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, EditorStoreHandle};
use crate::ui::primitives::tr;
use crate::ui::workbench::files_page::FilesPageView;
use crate::ui::workbench::files_tree::FilesSidebarMode;
use crate::widgets::code_diff::CodeViewerView;

impl FilesPageView {
    /// 异步刷新工作区目录树与 LSP 引擎状态。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let (h1, h2) = (host.agent.clone(), host.agent.clone());
            let tree_res = host
                .tokio
                .spawn(async move { services::files::list_dir(&h1, None, Some(4)) })
                .await;
            let lsp_res = host
                .tokio
                .spawn(async move { services::lsp::lsp_status(&h2).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                this.loaded_once = true;
                match tree_res {
                    Ok(Ok(listing)) => {
                        this.entries = listing.entries;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                if let Ok(st) = lsp_res {
                    this.lsp_status = Some(st);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 执行 BM25 或子串全文检索并切换侧栏到搜索结果模式。
    pub(super) fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.mode = FilesSidebarMode::Search;
        self.loading = true;
        let rank = if self.bm25_enabled {
            SearchRank::Bm25
        } else {
            SearchRank::Substring
        };
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::search::search_files(&host.agent, &query, None, Some(120), Some(rank))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match res {
                    Ok(Ok(r)) => {
                        this.search_hits = r.hits;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 打开工作区相对路径文件到编辑器并触发 LSP 诊断刷新。
    pub fn open_file(&mut self, rel_path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let path_c = rel_path.clone();
        match services::files::read_file(&host.agent, &rel_path) {
            Ok(res) => {
                let text = if res.binary {
                    "[binary file — read-only preview unavailable]".to_string()
                } else {
                    res.content
                };
                self.selected_path = Some(path_c.clone());
                self.read_only = res.binary || res.truncated;
                self.error = None;
                match &self.editor {
                    Some(ed) => ed.update(cx, |v, cx| {
                        v.set_readonly(self.read_only, cx);
                        v.set_document(path_c.clone(), &text, window, cx);
                    }),
                    None => {
                        let ro = self.read_only;
                        let ed =
                            cx.new(|cx| CodeViewerView::new(path_c.clone(), &text, ro, window, cx));
                        self.editor = Some(ed);
                    }
                }
                self.refresh_lsp_for_file(path_c, cx);
            }
            Err(e) => self.error = Some(e.msg),
        }
        cx.notify();
    }

    /// 预热并拉取指定文件的 LSP 诊断列表。
    pub(super) fn refresh_lsp_for_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if !self.lsp_status.as_ref().is_some_and(|s| s.enabled) {
            self.diagnostics.clear();
            return;
        }
        cx.spawn(async move |weak, cx| {
            let (a1, p1) = (host.agent.clone(), path.clone());
            let _ = host
                .tokio
                .spawn(async move { services::lsp::lsp_warmup(&a1, &p1).await })
                .await;
            let diags = host
                .tokio
                .spawn(async move { services::lsp::lsp_diagnostics(&host.agent, &path).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Ok(list)) = diags {
                    this.diagnostics = list;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 切换工作区 LSP 开关并在启用后刷新当前文件诊断。
    pub(super) fn toggle_lsp(&mut self, cx: &mut Context<Self>) {
        if self.lsp_busy {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let next = !self.lsp_status.as_ref().is_some_and(|s| s.enabled);
        self.lsp_busy = true;
        self.lsp_error = None;
        let sel = self.selected_path.clone();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::lsp::lsp_set_enabled(&host.agent, next).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.lsp_busy = false;
                match res {
                    Ok(Ok(st)) => {
                        this.lsp_status = Some(st);
                        if let Some(p) = sel {
                            this.refresh_lsp_for_file(p, cx);
                        }
                    }
                    Ok(Err(e)) => this.lsp_error = Some(e.msg),
                    Err(e) => this.lsp_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 将当前编辑器缓冲写回工作区文件并推送保存成功提示。
    pub(super) fn save_current(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(ed), Some(host)) = (
            self.selected_path.clone(),
            self.editor.as_ref(),
            cx.try_global::<HostRuntime>().cloned(),
        ) else {
            return;
        };
        let content = ed.read(cx).current_text(cx).to_string();
        self.saving = true;
        cx.notify();
        match services::files::write_file(&host.agent, &path, &content) {
            Ok(_) => {
                self.saving = false;
                if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        crate::stores::reducer::push_toast(
                            &mut s.state,
                            ToastKind::Success,
                            tr("common.saved", cx),
                        );
                        cx.notify();
                    });
                }
            }
            Err(e) => {
                self.saving = false;
                self.error = Some(e.msg);
            }
        }
        cx.notify();
    }

    /// 回退单个或全部待裁决 Diff Hunk 并同步刷新编辑器内容。
    pub(super) fn reject_hunk(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(path), Some(ed), Some(host), Some(eh)) = (
            self.selected_path.clone(),
            self.editor.as_ref().cloned(),
            cx.try_global::<HostRuntime>().cloned(),
            cx.try_global::<EditorStoreHandle>().cloned(),
        ) else {
            return;
        };
        let cur = ed.read(cx).current_text(cx).to_string();
        let restored = eh.0.update(cx, |es, cx| {
            if all {
                es.reject_all_sync(&host.agent, &path, &cur, cx)
            } else {
                es.reject_hunk_sync(&host.agent, &path, 0, &cur, cx)
            }
        });
        if let Some(text) = restored {
            ed.update(cx, |v, cx| v.set_document(path, &text, window, cx));
        }
    }
}
