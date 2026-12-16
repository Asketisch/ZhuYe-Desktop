//! Unified / Split Diff 原生审查控件（基于 `gpui-kit::diff` + `similar`）。
//!
//! 特性：
//! - 复用 `gpui_kit::component::diff::{Diff, DiffFile, DiffState}` 的虚拟列表与 Tree-sitter +
//!   `similar` 词级行内差分高亮；
//! - 响应 `UiPrefs.chat_diff_split` 在 `Unified` 与 `Split` 模式间无损切换并保持滚动位置；
//! - 超过 `INLINE_HIGHLIGHT_MAX_LINES`（2000 行）或超长行（>1000 字节）自动跳过高亮保流畅；
//! - 透出逆向 hunk 应用接口（复用 `stores::diff_hunks`）供审查撤回/逐块拒绝调用。

use std::borrow::Cow;
use std::collections::HashSet;

use gpui_kit::component::diff::{DiffFile, DiffParseError, DiffParseOptions};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use super::code_view::language_from_path;
use super::diff_files::{
    DIFF_INLINE_HIGHLIGHT_MAX_LINES, DiffFileSection, build_gpui_diff_element,
};
use crate::stores::diff_hunks::{
    DiffHunk, apply_inverse_all, apply_inverse_hunk, parse_unified_diff,
};
use crate::theme::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ThemeState};

/// 为缺少 `---`/`+++` 文件头的纯 hunk unified diff（如工具直出的 `TextDiff::unified_diff()`）补齐标准文件头，
/// 避免 `DiffFile::parse_with` 报错 `hunk has no file header`。
pub(crate) fn normalize_unified_patch<'a>(
    patch: &'a str,
    override_path: Option<&str>,
) -> Cow<'a, str> {
    let mut has_old_header = false;
    let mut has_new_header = false;
    let mut first_hunk_before_headers = false;
    for raw in patch.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("--- ") {
            has_old_header = true;
        } else if line.starts_with("+++ ") && has_old_header {
            has_new_header = true;
            break;
        } else if line.starts_with("@@ ") {
            first_hunk_before_headers = true;
            break;
        }
    }
    if !first_hunk_before_headers || (has_old_header && has_new_header) {
        return Cow::Borrowed(patch);
    }

    let sanitized_path = override_path
        .map(|p| p.replace(['\r', '\n', '\t'], " ").trim().to_string())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "changes.diff".to_string());
    let body = if patch.contains("\r\n") {
        Cow::Owned(patch.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(patch)
    };
    let normalized = format!(
        "--- {sanitized_path}\n+++ {sanitized_path}\n{}",
        body.trim_start_matches('\n')
    );
    Cow::Owned(normalized)
}

/// 解析 unified patch 为 `DiffFile` 列表，若指定单文件 `override_path` 则注入对应语法语言。
pub fn parse_patch_files(
    patch: &str,
    override_path: Option<&str>,
) -> Result<Vec<DiffFile>, DiffParseError> {
    if patch.trim().is_empty() {
        return Ok(Vec::new());
    }
    let normalized = normalize_unified_patch(patch, override_path);
    let options = DiffParseOptions::new().truncated_hunks(true);
    let mut files = DiffFile::parse_with(normalized.as_ref(), options)?;
    if let Some(path) = override_path.filter(|p| !p.trim().is_empty())
        && let Some(lang) = language_from_path(path)
        && files.len() == 1
    {
        files[0] = files[0].clone().with_language(lang);
    } else {
        for file in &mut files {
            if let Some(lang) = language_from_path(file.path().as_ref()) {
                *file = file.clone().with_language(lang);
            }
        }
    }
    Ok(files)
}

/// 从 patch 提取结构化 Hunk 列表（供逐块 Accept/Reject 使用）。
pub fn extract_review_hunks(patch: &str) -> Vec<DiffHunk> {
    parse_unified_diff(patch)
}

/// 在文件正文上逆向撤销指定索引的单个 Hunk。
pub fn revert_single_hunk(content: &str, hunks: &[DiffHunk], index: usize) -> Option<String> {
    let hunk = hunks.get(index)?;
    apply_inverse_hunk(content, hunk)
}

/// 在文件正文上逆向撤销全部 Hunk。
pub fn revert_all_hunks(content: &str, hunks: &[DiffHunk]) -> Option<String> {
    apply_inverse_all(content, hunks)
}

/// 虚拟化 Diff 审查视图实体（按文件分组、默认全部折叠并展示红删绿增行数）。
pub struct DiffViewerView {
    sections: Vec<DiffFileSection>,
    expanded: HashSet<String>,
    single_expanded_inline: bool,
    parse_error: Option<String>,
    raw_line_count: usize,
    split_mode: bool,
    empty_message: String,
}

impl DiffViewerView {
    /// 创建 Diff 审查视图（多文件/全局审查场景默认折叠全部变更文件）。
    pub fn new(
        patch: &str,
        override_path: Option<&str>,
        split_mode: bool,
        empty_message: impl Into<String>,
        _cx: &mut Context<Self>,
    ) -> Self {
        let raw_line_count = patch.lines().count();
        let (sections, parse_error) = match parse_patch_files(patch, override_path) {
            Ok(files) => (DiffFileSection::from_diff_files(files), None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        Self {
            sections,
            expanded: HashSet::new(),
            single_expanded_inline: false,
            parse_error,
            raw_line_count,
            split_mode,
            empty_message: empty_message.into(),
        }
    }

    /// 创建单文件内联直展 Diff 视图（供对话卡点击单文件 Diff 时直接展开正文）。
    pub fn new_expanded_inline(
        patch: &str,
        override_path: Option<&str>,
        split_mode: bool,
        empty_message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self::new(patch, override_path, split_mode, empty_message, cx);
        view.single_expanded_inline = true;
        if let Some(first) = view.sections.first() {
            view.expanded.insert(first.path.clone());
        }
        view
    }

    pub fn parse_error(&self) -> Option<&str> {
        self.parse_error.as_deref()
    }

    pub fn is_split_mode(&self) -> bool {
        self.split_mode
    }

    pub fn file_count(&self, _cx: &gpui_kit::App) -> usize {
        self.sections.len()
    }

    /// 判断指定路径文件当前是否处于展开态。
    pub fn is_file_expanded(&self, path: &str) -> bool {
        self.expanded.contains(path)
    }

    /// 返回当前解析出的文件列表及其 `(path, added, removed)` 统计。
    pub fn file_stats(&self) -> Vec<(&str, usize, usize)> {
        self.sections
            .iter()
            .map(|s| (s.path.as_str(), s.added, s.removed))
            .collect()
    }

    /// 切换指定变更文件的折叠/展开态。
    pub fn toggle_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_string());
        }
        cx.notify();
    }

    /// 切换 Unified / Split 分栏模式。
    pub fn set_split_mode(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.split_mode == split {
            return;
        }
        self.split_mode = split;
        for sec in &self.sections {
            sec.sync_mode(split, cx);
        }
        cx.notify();
    }

    /// 替换为新的统一 diff 补丁内容，并重置为全部文件默认折叠。
    pub fn set_patch(&mut self, patch: &str, override_path: Option<&str>, cx: &mut Context<Self>) {
        self.raw_line_count = patch.lines().count();
        self.expanded.clear();
        match parse_patch_files(patch, override_path) {
            Ok(files) => {
                self.parse_error = None;
                self.sections = DiffFileSection::from_diff_files(files);
                if self.single_expanded_inline
                    && let Some(first) = self.sections.first()
                {
                    self.expanded.insert(first.path.clone());
                }
            }
            Err(err) => {
                self.parse_error = Some(err.to_string());
                self.sections.clear();
            }
        }
        cx.notify();
    }
}

impl Render for DiffViewerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let enable_syntax = self.raw_line_count <= DIFF_INLINE_HIGHLIGHT_MAX_LINES;
        let file_count = self.sections.len();

        let container = div()
            .id("zhuye-diff-viewer")
            .debug_selector(|| "zhuye-diff-viewer".into())
            .size_full()
            .overflow_hidden()
            .rounded(px(RADIUS_MD))
            .bg(theme.surface)
            .border_1()
            .border_color(theme.line);

        if let Some(err) = self.parse_error.as_ref() {
            return container
                .p_3()
                .text_color(theme.danger)
                .text_size(px(theme.fs_sm))
                .child(
                    div()
                        .debug_selector(|| "zhuye-diff-error".into())
                        .child(err.clone()),
                );
        }

        if file_count == 0 {
            return container
                .p_4()
                .text_color(theme.fg_3)
                .text_size(px(theme.fs_sm))
                .child(self.empty_message.clone());
        }

        if self.single_expanded_inline && file_count == 1 {
            let split = self.split_mode;
            let state = self.sections[0].ensure_state(split, cx);
            return container
                .child(build_gpui_diff_element(&state, true, enable_syntax).size_full());
        }

        let split = self.split_mode;
        let expanded_set = self.expanded.clone();
        let rows: Vec<_> = self
            .sections
            .iter_mut()
            .map(|sec| {
                let is_open = expanded_set.contains(&sec.path);
                let state = is_open.then(|| sec.ensure_state(split, cx));
                let vh = sec.viewport_height(360.0);
                (sec.path.clone(), sec.added, sec.removed, is_open, state, vh)
            })
            .collect();

        let hover = theme.fill;
        container.child(
            div()
                .id("zhuye-diff-files-scroll")
                .size_full()
                .overflow_y_scrollbar()
                .p(px(8.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(rows.into_iter().enumerate().map(
                    |(idx, (path, added, removed, is_open, state, vh))| {
                        let click_path = path.clone();
                        let hdr_id = format!("diff-file-hdr-{idx}");
                        let hdr_dbg = hdr_id.clone();
                        div()
                            .rounded(px(RADIUS_SM))
                            .border_1()
                            .border_color(if is_open {
                                theme.accent_line
                            } else {
                                theme.line
                            })
                            .bg(theme.bg_2)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id(gpui_kit::SharedString::from(hdr_id))
                                    .debug_selector(move || hdr_dbg.clone())
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_file(&click_path, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                Icon::new(if is_open {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                })
                                                .size(px(12.0))
                                                .text_color(theme.fg_3),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_size(px(theme.fs_xs))
                                                    .text_color(theme.fg)
                                                    .child(path),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_size(px(theme.fs_xs))
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(RADIUS_XS))
                                                    .bg(theme.diff_add_bg)
                                                    .text_color(theme.diff_add_fg)
                                                    .child(format!("+{added}")),
                                            )
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(RADIUS_XS))
                                                    .bg(theme.diff_del_bg)
                                                    .text_color(theme.diff_del_fg)
                                                    .child(format!("−{removed}")),
                                            ),
                                    ),
                            )
                            .when_some(state, |card, st| {
                                card.child(
                                    div()
                                        .w_full()
                                        .h(px(vh))
                                        .border_t_1()
                                        .border_color(theme.line)
                                        .child(
                                            build_gpui_diff_element(&st, false, enable_syntax)
                                                .size_full(),
                                        ),
                                )
                            })
                    },
                )),
        )
    }
}
