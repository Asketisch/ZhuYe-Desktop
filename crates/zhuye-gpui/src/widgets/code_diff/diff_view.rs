//! Unified / Split Diff 原生审查控件（基于 `gpui-kit::diff` + `similar`）。
//!
//! 特性：
//! - 复用 `gpui_kit::component::diff::{Diff, DiffFile, DiffState}` 的虚拟列表与 Tree-sitter +
//!   `similar` 词级行内差分高亮；
//! - 响应 `UiPrefs.chat_diff_split` 在 `Unified` 与 `Split` 模式间无损切换并保持滚动位置；
//! - 超过 `INLINE_HIGHLIGHT_MAX_LINES`（2000 行）或超长行（>1000 字节）自动跳过高亮保流畅；
//! - 透出逆向 hunk 应用接口（复用 `stores::diff_hunks`）供审查撤回/逐块拒绝调用。

use std::borrow::Cow;

use gpui_kit::component::diff::{
    Diff, DiffChangeIndicator, DiffFile, DiffHoverHighlight, DiffHunkSeparator, DiffInlineUnit,
    DiffMode, DiffParseError, DiffParseOptions, DiffState,
};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled, Window, div, px,
};

use super::code_view::language_from_path;
use crate::stores::diff_hunks::{
    DiffHunk, apply_inverse_all, apply_inverse_hunk, parse_unified_diff,
};
use crate::theme::{RADIUS_MD, ThemeState};

/// 超过该行数不做语法高亮（对齐 `DiffViewer.tsx` 性能护栏）。
pub const DIFF_INLINE_HIGHLIGHT_MAX_LINES: usize = 2000;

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

/// 虚拟化 Diff 审查视图实体。
pub struct DiffViewerView {
    diff_state: Entity<DiffState>,
    parse_error: Option<String>,
    raw_line_count: usize,
    split_mode: bool,
    empty_message: String,
}

impl DiffViewerView {
    /// 创建 Diff 审查视图，支持传入初始补丁文本与单/双栏模式。
    pub fn new(
        patch: &str,
        override_path: Option<&str>,
        split_mode: bool,
        empty_message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let raw_line_count = patch.lines().count();
        let (files, parse_error) = match parse_patch_files(patch, override_path) {
            Ok(files) => (files, None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        let mode = if split_mode {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        let diff_state = cx.new(|cx| {
            DiffState::new(files, cx)
                .with_mode(mode)
                .with_inline_unit(Some(DiffInlineUnit::Word))
                .with_inline_max_line_length(1000)
                .with_syntax_max_line_length(1000)
        });
        Self {
            diff_state,
            parse_error,
            raw_line_count,
            split_mode,
            empty_message: empty_message.into(),
        }
    }

    pub fn parse_error(&self) -> Option<&str> {
        self.parse_error.as_deref()
    }

    pub fn is_split_mode(&self) -> bool {
        self.split_mode
    }

    pub fn file_count(&self, cx: &App) -> usize {
        self.diff_state.read(cx).files().len()
    }

    /// 切换 Unified / Split 分栏模式。
    pub fn set_split_mode(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.split_mode == split {
            return;
        }
        self.split_mode = split;
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        self.diff_state.update(cx, |state, cx| {
            state.set_mode(mode, cx);
        });
        cx.notify();
    }

    /// 替换为新的统一 diff 补丁内容。
    pub fn set_patch(&mut self, patch: &str, override_path: Option<&str>, cx: &mut Context<Self>) {
        self.raw_line_count = patch.lines().count();
        match parse_patch_files(patch, override_path) {
            Ok(files) => {
                self.parse_error = None;
                self.diff_state.update(cx, |state, cx| {
                    state.set_files(files, cx);
                });
            }
            Err(err) => {
                self.parse_error = Some(err.to_string());
                self.diff_state.update(cx, |state, cx| {
                    state.set_files(Vec::new(), cx);
                });
            }
        }
        cx.notify();
    }
}

impl Render for DiffViewerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let enable_syntax = self.raw_line_count <= DIFF_INLINE_HIGHLIGHT_MAX_LINES;
        let file_count = self.diff_state.read(cx).files().len();

        let mut container = div()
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

        container = container.child(
            Diff::new(&self.diff_state)
                .line_number(true)
                .syntax_highlight(enable_syntax)
                .header_visible(true)
                .sticky_header(true)
                .hover_highlight(DiffHoverHighlight::Line)
                .hunk_separator(DiffHunkSeparator::Metadata)
                .change_indicator(DiffChangeIndicator::Signs)
                .change_background(true)
                .size_full(),
        );
        container
    }
}
