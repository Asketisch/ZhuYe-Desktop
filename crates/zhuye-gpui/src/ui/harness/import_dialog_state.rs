//! 外部会话导入向导弹窗状态机（来源筛选、异步扫描、手动挑选、预演与落盘执行）。

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, FocusHandle, Focusable, Window};
use zhuye_desktop_host::domain::session_import::{
    DiscoveredImportSession, ImportBatchReport, ImportOptions, ImportSourceKind,
};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::nav::NavController;
use crate::ui::primitives::{tr, tr_vars};

/// 外部 Agent 会话导入弹窗的受控状态实体。
pub(crate) struct ImportDialogState {
    pub(crate) base_override: Option<PathBuf>,
    pub(crate) home_override: Option<PathBuf>,
    pub(crate) source_filter: ImportSourceKind,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) items: Vec<DiscoveredImportSession>,
    pub(crate) selected: HashSet<PathBuf>,
    pub(crate) loading: bool,
    pub(crate) running: bool,
    pub(crate) dry_run: bool,
    pub(crate) include_thinking: bool,
    pub(crate) force: bool,
    pub(crate) error: Option<String>,
    pub(crate) report: Option<ImportBatchReport>,
    pub(crate) focus_handle: FocusHandle,
}

impl Focusable for ImportDialogState {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ImportDialogState {
    /// 创建弹窗状态（可选指定测试隔离 Rollout / Home 根目录）。
    pub(crate) fn new(
        base_override: Option<PathBuf>,
        home_override: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ph = tr("import.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.subscribe_in(&search_input, window, |_, _, ev: &InputEvent, _w, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            base_override,
            home_override,
            source_filter: ImportSourceKind::Auto,
            search_input,
            items: Vec::new(),
            selected: HashSet::new(),
            loading: false,
            running: false,
            dry_run: false,
            include_thinking: false,
            force: false,
            error: None,
            report: None,
            focus_handle: cx.focus_handle(),
        }
    }

    /// 按当前或指定来源触发本地扫描并默认选中尚未导入的会话。
    pub(crate) fn discover(&mut self, kind: ImportSourceKind, cx: &mut Context<Self>) {
        self.source_filter = kind;
        self.loading = true;
        self.error = None;
        self.report = None;
        cx.notify();

        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            self.loading = false;
            cx.notify();
            return;
        };
        let base = self.base_override.clone();
        let home = self.home_override.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::sessions::discover_importable_sessions_scoped(base, home, kind).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match res {
                    Ok(Ok(found)) => this.replace_discovered_items(found),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 同步替换扫描结果集合（供异步任务回调与无头单元测试直接调用）。
    pub(crate) fn replace_discovered_items(&mut self, found: Vec<DiscoveredImportSession>) {
        self.selected = found
            .iter()
            .filter(|item| !item.already_exists)
            .map(|item| item.path.clone())
            .collect();
        self.items = found;
    }

    /// 弹出系统多文件选择器挑选 JSONL 文件并合并入候选清单。
    pub(crate) fn pick_and_inspect(&mut self, cx: &mut Context<Self>) {
        let prompt = tr("import.pickFiles", cx);
        let task = pick_files(true, prompt, cx);
        let base = self.base_override.clone();
        let host = cx.try_global::<HostRuntime>().cloned();
        cx.spawn(async move |weak, cx| {
            let picked = task.await;
            if picked.is_empty() {
                return;
            }
            let Some(host) = host else {
                return;
            };
            let res = host
                .tokio
                .spawn(async move { services::sessions::inspect_import_paths(picked, base).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(Ok(found)) => this.merge_inspected_items(found),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 将手动挑选的解析摘要合并到当前列表并自动勾选其中未导入项。
    pub(crate) fn merge_inspected_items(&mut self, found: Vec<DiscoveredImportSession>) {
        for item in found {
            if !self.items.iter().any(|existing| existing.path == item.path) {
                if !item.already_exists {
                    self.selected.insert(item.path.clone());
                }
                self.items.push(item);
            } else {
                self.selected.insert(item.path.clone());
            }
        }
        self.items.sort_by_key(|a| std::cmp::Reverse(a.started_at));
    }

    /// 按搜索词筛选可见列表。
    pub(crate) fn filtered_items(&self, cx: &App) -> Vec<DiscoveredImportSession> {
        let q = self
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        self.items
            .iter()
            .filter(|item| {
                if q.is_empty() {
                    return true;
                }
                item.title.to_ascii_lowercase().contains(&q)
                    || item.preview.to_ascii_lowercase().contains(&q)
                    || item.model.to_ascii_lowercase().contains(&q)
                    || item.source_id.to_ascii_lowercase().contains(&q)
                    || item
                        .workspace
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            })
            .cloned()
            .collect()
    }

    /// 切换单个会话文件的选中状态。
    pub(crate) fn toggle_item(&mut self, path: &PathBuf, checked: bool, cx: &mut Context<Self>) {
        if checked {
            self.selected.insert(path.clone());
        } else {
            self.selected.remove(path);
        }
        cx.notify();
    }

    /// 全选或仅选未导入或清空当前可见清单。
    pub(crate) fn select_filtered(&mut self, only_new: bool, clear: bool, cx: &mut Context<Self>) {
        if clear {
            self.selected.clear();
            cx.notify();
            return;
        }
        let visible = self.filtered_items(cx);
        for item in visible {
            if only_new && item.already_exists {
                self.selected.remove(&item.path);
            } else {
                self.selected.insert(item.path);
            }
        }
        cx.notify();
    }

    /// 执行预演或实际批量导入。
    pub(crate) fn run_import(&mut self, cx: &mut Context<Self>) {
        if self.running || self.loading {
            return;
        }
        let selected_items: Vec<&DiscoveredImportSession> = self
            .items
            .iter()
            .filter(|item| self.selected.contains(&item.path))
            .collect();
        if selected_items.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = selected_items
            .iter()
            .map(|item| item.path.clone())
            .collect();
        let kind = if self.source_filter != ImportSourceKind::Auto
            && selected_items
                .iter()
                .all(|item| item.kind == self.source_filter)
        {
            self.source_filter
        } else {
            ImportSourceKind::Auto
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.running = true;
        self.error = None;
        cx.notify();

        let opts = ImportOptions {
            include_thinking: self.include_thinking,
            keep_injected: false,
            include_sidechain: false,
            force: self.force,
            dry_run: self.dry_run,
        };
        let base = self.base_override.clone();

        cx.spawn(async move |weak, cx| {
            let res =
                host.tokio
                    .spawn(async move {
                        services::sessions::import_sessions(paths, kind, opts, base).await
                    })
                    .await;
            let _ = weak.update(cx, |this, cx| {
                this.running = false;
                match res {
                    Ok(Ok(report)) => this.apply_import_report(report, cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 应用导入批次报告：若写入磁盘则更新 `already_exists` 标记、触发侧栏重刷与成功提示。
    pub(crate) fn apply_import_report(
        &mut self,
        report: ImportBatchReport,
        cx: &mut Context<Self>,
    ) {
        if !report.dry_run && !report.imported.is_empty() {
            let written_ids: HashSet<String> = report
                .imported
                .iter()
                .map(|o| o.thread_id.clone())
                .collect();
            for item in &mut self.items {
                if written_ids.contains(&item.thread_id) {
                    item.already_exists = true;
                    if !self.force {
                        self.selected.remove(&item.path);
                    }
                }
            }
            if self.base_override.is_none() {
                let mut imported_workspaces = Vec::new();
                for outcome in &report.imported {
                    if let Some(ws) = outcome
                        .workspace
                        .as_deref()
                        .map(str::trim)
                        .filter(|w| !w.is_empty())
                        && !imported_workspaces.iter().any(|seen| seen == ws)
                    {
                        imported_workspaces.push(ws.to_string());
                    }
                }
                let imported_sids: Vec<String> = report
                    .imported
                    .iter()
                    .map(|o| o.thread_id.clone())
                    .collect();
                crate::ui::harness::sidebar_ops::record_pending_import_reveal(
                    imported_workspaces,
                    imported_sids,
                    cx,
                );
                NavController::refresh_sessions_and_workspaces(cx);
            }
            let count = report.imported.len().to_string();
            let msg = tr_vars("import.doneToast", &[("count", &count)], cx);
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                h.0.update(cx, |s, cx| {
                    crate::stores::reducer::push_toast(&mut s.state, ToastKind::Success, msg);
                    cx.notify();
                });
            }
        }
        self.report = Some(report);
    }
}
