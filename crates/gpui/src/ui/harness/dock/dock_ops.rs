//! 右侧 Dock 数据加载与异步动作扩展（Diff 审查加载、工作区文件列举与右侧分栏预览）。

use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;

use super::DockPanelView;
use crate::app::HostRuntime;
use crate::ui::nav::ShellActions;
use crate::ui::primitives::tr;
use crate::widgets::code_diff::{CodeViewerView, DiffViewerView};

impl DockPanelView {
    /// 异步刷新右侧栏「审查」标签页 Diff 视图（无工作区时保持为空）。
    pub fn refresh_review_diff(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let expected_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
        if expected_ws.is_none() {
            let empty_msg = tr("git.clean", cx);
            match &self.review_diff {
                Some(ent) => ent.update(cx, |v, cx| v.set_patch("", None, cx)),
                None => {
                    let ent = cx.new(|cx| DiffViewerView::new("", None, false, empty_msg, cx));
                    self.review_diff = Some(ent);
                }
            }
            cx.notify();
            return;
        }
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let diff = host
                .spawn(async move {
                    match services::git::git_status_async(&agent).await {
                        Ok(st) if st.is_repo => {
                            services::git::git_working_tree_diff_async(&agent, &st.entries)
                                .await
                                .unwrap_or_default()
                        }
                        _ => String::new(),
                    }
                })
                .await
                .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                if crate::ui::workspace_tokens::active_workspace_path(cx) != expected_ws {
                    return;
                }
                let empty_msg = tr("git.clean", cx);
                match &this.review_diff {
                    Some(ent) => ent.update(cx, |v, cx| v.set_patch(&diff, None, cx)),
                    None => {
                        let ent =
                            cx.new(|cx| DiffViewerView::new(&diff, None, false, empty_msg, cx));
                        this.review_diff = Some(ent);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 异步刷新右侧栏工作区文件树（空白/无工作区会话保持空列表，不扫描兜底目录）。
    pub fn refresh_files(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let expected_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
        if expected_ws.is_none() {
            self.files_root.clear();
            self.files_entries.clear();
            self.preview_path = None;
            self.code_preview = None;
            self.files_loading = false;
            cx.notify();
            return;
        }
        self.files_loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let listing = host
                .spawn_agent(|agent| async move {
                    services::files::list_dir_async(&agent, None, Some(4)).await
                })
                .await
                .ok()
                .and_then(|r| r.ok());
            let _ = weak.update(cx, |this, cx| {
                if crate::ui::workspace_tokens::active_workspace_path(cx) != expected_ws {
                    this.files_loading = false;
                    cx.notify();
                    return;
                }
                if let Some(l) = listing {
                    this.files_root = l.root;
                    this.files_entries = l.entries;
                } else {
                    this.files_root.clear();
                    this.files_entries.clear();
                }
                this.files_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_file_preview(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        self.preview_path = Some(path.clone());
        let window_handle = window.window_handle();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let req_path = path.clone();
            let file_res = if agent.is_foreground_remote() {
                host.spawn(async move {
                    services::files::read_file_async(&agent, &req_path)
                        .await
                        .ok()
                })
                .await
                .ok()
                .flatten()
            } else {
                cx.background_executor()
                    .spawn(async move { services::files::read_file(&agent, &req_path).ok() })
                    .await
            };
            let Some(file_res) = file_res else {
                return;
            };
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.preview_path.as_deref() != Some(path.as_str()) {
                        return;
                    }
                    let content = if file_res.binary {
                        tr("files.binary", cx)
                    } else {
                        file_res.content
                    };
                    match &this.code_preview {
                        Some(ent) => ent.update(cx, |v, cx| {
                            v.set_document(path.clone(), &content, window, cx);
                        }),
                        None => {
                            let ent = cx.new(|cx| {
                                CodeViewerView::new(path.clone(), &content, true, window, cx)
                            });
                            this.code_preview = Some(ent);
                        }
                    }
                    ShellActions::update_with_prefs(cx, |s, prefs, cx| {
                        if s.dock_width < 600 {
                            s.dock_width = 620;
                            if let Some(p) = prefs {
                                p.update(|d| d.shell_ui.dock_width = s.dock_width);
                            }
                            cx.notify();
                        }
                    });
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
