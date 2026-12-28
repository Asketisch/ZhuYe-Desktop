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
        let remote_mode = host.agent.is_foreground_remote();
        let expected_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
        self.remote_mode = remote_mode;
        if expected_ws.is_none() {
            self.entries.clear();
            self.search_hits.clear();
            self.lsp_status = None;
            self.diagnostics.clear();
            self.error = None;
            self.loading = false;
            self.loaded_once = true;
            cx.notify();
            return;
        }
        self.loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let (h1, h2) = (host.agent.clone(), host.agent.clone());
            let tree_res = host
                .spawn(async move { services::files::list_dir_async(&h1, None, Some(4)).await })
                .await;
            let lsp_res = if remote_mode {
                Ok(None)
            } else {
                host.spawn(async move { Some(services::lsp::lsp_status(&h2).await) })
                    .await
            };
            let _ = weak.update(cx, |this, cx| {
                if crate::ui::workspace_tokens::active_workspace_path(cx) != expected_ws {
                    this.loading = false;
                    cx.notify();
                    return;
                }
                this.loading = false;
                this.loaded_once = true;
                this.remote_mode = remote_mode;
                match tree_res {
                    Ok(Ok(listing)) => {
                        this.entries = listing.entries;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                match lsp_res {
                    Ok(Some(st)) => this.lsp_status = Some(st),
                    Ok(None) => {
                        this.lsp_status = None;
                        this.diagnostics.clear();
                    }
                    Err(_) => {}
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
                .spawn_agent(|agent| async move {
                    services::search::search_files_async(
                        &agent,
                        &query,
                        None,
                        Some(120),
                        Some(rank),
                    )
                    .await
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

    /// 异步打开工作区相对路径文件到编辑器并触发本地 LSP 诊断刷新。
    pub fn open_file(&mut self, rel_path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.open_seq = self.open_seq.saturating_add(1);
        let my_seq = self.open_seq;
        let path_c = rel_path.clone();
        let is_remote = host.agent.is_foreground_remote();
        cx.spawn_in(window, async move |weak, cx| {
            let (agent, req) = (host.agent.clone(), path_c.clone());
            let res = host
                .spawn(async move { services::files::read_file_async(&agent, &req).await })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.open_seq != my_seq {
                    return;
                }
                match res {
                    Ok(Ok(res)) => {
                        let text = if res.binary {
                            "[binary file — read-only preview unavailable]".to_string()
                        } else {
                            res.content
                        };
                        this.selected_path = Some(path_c.clone());
                        this.read_only = res.binary || res.truncated;
                        this.error = None;
                        match &this.editor {
                            Some(ed) => ed.update(cx, |v, cx| {
                                v.set_readonly(this.read_only, cx);
                                v.set_document(path_c.clone(), &text, window, cx);
                            }),
                            None => {
                                let ro = this.read_only;
                                let ed = cx.new(|cx| {
                                    CodeViewerView::new(path_c.clone(), &text, ro, window, cx)
                                });
                                this.editor = Some(ed);
                            }
                        }
                        if !is_remote {
                            this.refresh_lsp_for_file(path_c, cx);
                        } else {
                            this.diagnostics.clear();
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 预热并拉取指定文件的 LSP 诊断列表（远端 SSH 模式跳过本地 LSP）。
    pub(super) fn refresh_lsp_for_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        if host.agent.is_foreground_remote() || !self.lsp_status.as_ref().is_some_and(|s| s.enabled)
        {
            self.diagnostics.clear();
            return;
        }
        cx.spawn(async move |weak, cx| {
            let (a1, p1) = (host.agent.clone(), path.clone());
            let _ = host
                .spawn(async move { services::lsp::lsp_warmup(&a1, &p1).await })
                .await;
            let diags = host
                .spawn_agent(
                    |agent| async move { services::lsp::lsp_diagnostics(&agent, &path).await },
                )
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
        if self.lsp_busy || self.remote_mode {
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
                .spawn_agent(
                    |agent| async move { services::lsp::lsp_set_enabled(&agent, next).await },
                )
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

    /// 将当前编辑器缓冲异步写回工作区文件并推送保存成功提示。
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
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::files::write_file_async(&agent, &path, &content).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.saving = false;
                match res {
                    Ok(Ok(_)) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                let msg = tr("common.saved", cx);
                                s.push_toast(ToastKind::Success, msg, cx);
                            });
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 异步回退单个或全部待裁决 Diff Hunk 并同步刷新编辑器内容。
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
        let (restored, expected_gen) = {
            let store = eh.0.read(cx);
            let Some(restored) = store.compute_reject_text(&path, all, &cur) else {
                return;
            };
            (restored, store.pending_gen(&path))
        };
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let (p_bg, t_bg) = (path.clone(), restored.clone());
            let res = host
                .spawn_agent(|agent| async move {
                    services::files::write_file_async(&agent, &p_bg, &t_bg).await
                })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                this.saving = false;
                match res {
                    Ok(Ok(_)) => {
                        eh.0.update(cx, |es, cx| {
                            let _ = es.finish_reject_if_gen(&path, all, expected_gen, cx);
                        });
                        if let Some(cur_ed) = &this.editor {
                            cur_ed.update(cx, |v, cx| v.set_document(path, &restored, window, cx));
                        }
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
