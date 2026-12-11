//! 工作区左侧目录树与 BM25/文本搜索侧栏渲染（从 `files_page.rs` 拆出，守 500 行预算）。

use std::collections::HashSet;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;
use zhuye_desktop_host::services::lsp::LspDiagnostic;
use zhuye_desktop_host::services::search::FileSearchHit;

use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::ui::primitives::{
    TargetUiCallback, UnitUiCallback, badge_pill, icon_btn_tip, pill_btn, tr, tr_vars,
};

/// 文件树 / 搜索侧栏事件闭包。
pub(crate) struct FilesSidebarCallbacks {
    pub on_toggle_bm25: UnitUiCallback,
    pub on_refresh: UnitUiCallback,
    pub on_toggle_dir: TargetUiCallback,
    pub on_open_file: TargetUiCallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilesSidebarMode {
    Tree,
    Search,
}

/// 文件树侧栏只读渲染状态借用包。
pub(crate) struct FilesSidebarState<'a> {
    pub mode: FilesSidebarMode,
    pub bm25_enabled: bool,
    pub search_input: &'a Entity<InputState>,
    pub entries: &'a [DirEntry],
    pub collapsed_dirs: &'a HashSet<String>,
    pub search_hits: &'a [FileSearchHit],
    pub selected_path: Option<&'a str>,
}

/// 渲染工作区左侧文件树 / BM25 搜索结果面板。
pub(crate) fn render_files_sidebar(
    state: FilesSidebarState<'_>,
    t: &ZhuyeTheme,
    cx: &App,
    cb: FilesSidebarCallbacks,
) -> AnyElement {
    let FilesSidebarState {
        mode,
        bm25_enabled,
        search_input,
        entries,
        collapsed_dirs,
        search_hits,
        selected_path,
    } = state;
    let FilesSidebarCallbacks {
        on_toggle_bm25,
        on_refresh,
        on_toggle_dir,
        on_open_file,
    } = cb;
    let fill = t.fill;
    let query = search_input.read(cx).value().to_lowercase();
    let visible_entries: Vec<&DirEntry> = entries
        .iter()
        .filter(|e| {
            if !query.is_empty() && mode == FilesSidebarMode::Tree {
                return e.path.to_lowercase().contains(&query);
            }
            !collapsed_dirs.iter().any(|dir| {
                e.path.starts_with(dir)
                    && e.path.len() > dir.len()
                    && matches!(e.path.as_bytes().get(dir.len()), Some(b'/' | b'\\'))
            })
        })
        .take(300)
        .collect();

    div()
        .w(px(270.0))
        .h_full()
        .border_r_1()
        .border_color(t.line)
        .bg(t.bg_2)
        .flex()
        .flex_col()
        .child(
            div()
                .p(px(10.0))
                .border_b_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(t.fg)
                                .child(tr("files.title", cx)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    pill_btn(
                                        "files-bm25",
                                        if bm25_enabled { "BM25" } else { "Text" },
                                        bm25_enabled,
                                        t,
                                    )
                                    .on_click(move |_, w, cx| on_toggle_bm25(w, cx)),
                                )
                                .child(
                                    icon_btn_tip(
                                        "files-refresh",
                                        IconName::RefreshCw,
                                        false,
                                        tr("common.refresh", cx),
                                        t,
                                    )
                                    .on_click(move |_, w, cx| on_refresh(w, cx)),
                                ),
                        ),
                )
                .child(Input::new(search_input).cleanable(true)),
        )
        .child(
            div()
                .id("files-tree-scroll")
                .flex_1()
                .overflow_y_scrollbar()
                .p(px(6.0))
                .flex()
                .flex_col()
                .gap(px(1.0))
                .when(mode == FilesSidebarMode::Tree, |el| {
                    el.children(visible_entries.into_iter().map(|entry| {
                        let is_dir = entry.kind == "dir";
                        let is_sel = selected_path == Some(entry.path.as_str());
                        let indent = (entry.depth as f32) * 12.0;
                        let path_c = entry.path.clone();
                        let on_dir = on_toggle_dir.clone();
                        let on_file = on_open_file.clone();
                        div()
                            .id(gpui_kit::SharedString::from(format!("fp-{}", entry.path)))
                            .pl(px(8.0 + indent))
                            .pr(px(8.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_XS))
                            .bg(if is_sel { t.surface_2 } else { t.bg_2 })
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill))
                            .on_click(move |_, window, cx| {
                                if is_dir {
                                    on_dir(path_c.clone(), window, cx);
                                } else {
                                    on_file(path_c.clone(), window, cx);
                                }
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(t.fs_xs))
                            .text_color(if is_sel { t.fg } else { t.fg_2 })
                            .child(
                                Icon::new(if is_dir {
                                    IconName::Folder
                                } else {
                                    IconName::FileText
                                })
                                .size(px(13.0))
                                .text_color(if is_dir {
                                    t.fg_3
                                } else {
                                    t.accent
                                }),
                            )
                            .child(div().flex_1().truncate().child(entry.name.clone()))
                    }))
                })
                .when(mode == FilesSidebarMode::Search, |el| {
                    el.children(search_hits.iter().enumerate().map(|(i, hit)| {
                        let path_c = hit.path.clone();
                        let on_file = on_open_file.clone();
                        div()
                            .id(gpui_kit::SharedString::from(format!("hit-{i}")))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(RADIUS_XS))
                            .cursor_pointer()
                            .hover(move |s| s.bg(fill))
                            .on_click(move |_, window, cx| on_file(path_c.clone(), window, cx))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(t.fg_2)
                                    .truncate()
                                    .child(format!("{}:{}", hit.path, hit.line)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(t.fg_4)
                                    .truncate()
                                    .child(hit.context.clone()),
                            )
                    }))
                }),
        )
        .into_any_element()
}

/// 渲染底部被动缓存的 LSP 诊断面板（最多展示 20 条）。
pub(crate) fn render_diagnostics_panel(
    diagnostics: &[LspDiagnostic],
    t: &ZhuyeTheme,
) -> AnyElement {
    div()
        .max_h(px(130.0))
        .overflow_y_scrollbar()
        .border_t_1()
        .border_color(t.line)
        .bg(t.surface)
        .px(px(14.0))
        .py(px(8.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(diagnostics.iter().take(20).map(|d| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(t.fs_xs))
                .child(badge_pill(
                    &d.severity,
                    if d.severity == "error" {
                        t.danger_bg
                    } else {
                        t.warn_bg
                    },
                    if d.severity == "error" {
                        t.danger
                    } else {
                        t.warn
                    },
                    t,
                ))
                .child(
                    div()
                        .text_color(t.fg_4)
                        .child(format!("L{}:{}", d.line, d.column)),
                )
                .child(div().flex_1().text_color(t.fg_2).child(d.message.clone()))
        }))
        .into_any_element()
}

/// 渲染顶部待裁决 Diff Hunk 提示条。
pub(super) fn render_pending_hunks_banner<F1, F2, F3>(
    hunks_len: usize,
    t: &ZhuyeTheme,
    cx: &App,
    on_revert_first: F1,
    on_reject_all: F2,
    on_accept_all: F3,
) -> gpui_kit::Div
where
    F1: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    F2: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    F3: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .px(px(14.0))
        .py(px(6.0))
        .bg(t.warn_bg)
        .border_b_1()
        .border_color(t.warn)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(t.fs_xs))
                .text_color(t.warn)
                .child(tr_vars(
                    "files.pendingHunks",
                    &[("count", hunks_len.to_string())],
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    pill_btn("hunk-rev-1", tr("files.revertFirst", cx), false, t)
                        .on_click(on_revert_first),
                )
                .child(
                    pill_btn("hunk-rev-all", tr("files.rejectAll", cx), false, t)
                        .on_click(on_reject_all),
                )
                .child(
                    pill_btn("hunk-acc-all", tr("files.acceptAll", cx), true, t)
                        .on_click(on_accept_all),
                ),
        )
}
