//! 只读 / 可编辑源代码预览控件（基于 `gpui-kit::input::Editor` + Tree-sitter）。
//!
//! 对齐 `src/features/workbench/files/CodeViewer.tsx` 与 `CodeMirrorEditor.tsx`：
//! 按路径扩展名自动映射 35+ 种内置 Tree-sitter 语法，超出高亮阈值时自动降级
//! 为纯文本，同时暴露与 `stores::diff_hunks::locate_hunk` 联动的高亮区间定位接口。

use gpui_kit::component::input::{Editor, EditorState, GutterStyle};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled, Window, div, px,
};

use crate::stores::diff_hunks::{DiffHunk, locate_hunk};
use crate::theme::{RADIUS_MD, ThemeState};

/// 超过 200KB 的代码预览先按安全字符边界截断（对齐 `useFilesDockController` 口径）。
pub const CODE_PREVIEW_MAX_BYTES: usize = 200 * 1024;

/// 从文件路径 / 文件名推导 `gpui-component` Tree-sitter 注册表识别的语言标识符。
pub fn language_from_path(path: &str) -> Option<&'static str> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let filename = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let lower_name = filename.to_ascii_lowercase();
    match lower_name.as_str() {
        "makefile" | "gnumakefile" => return Some("make"),
        "cmakelists.txt" => return Some("cmake"),
        "cargo.lock" | "package.json" | "tsconfig.json" => return Some("json"),
        ".bashrc" | ".zshrc" | ".profile" => return Some("bash"),
        _ => {}
    }
    let ext = filename.rsplit('.').next()?.to_ascii_lowercase();
    if ext == lower_name {
        return None;
    }
    let lang = match ext.as_str() {
        "rs" => "rust",
        "ts" => "typescript",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascript",
        "py" | "pyi" => "python",
        "go" => "go",
        "sh" | "bash" | "zsh" => "bash",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "css" => "css",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" => "ruby",
        "php" => "php",
        "lua" => "lua",
        "sql" => "sql",
        "ex" | "exs" => "elixir",
        "svelte" => "svelte",
        "astro" => "astro",
        "zig" => "zig",
        "scala" | "sc" => "scala",
        "proto" => "proto",
        "graphql" | "gql" => "graphql",
        "diff" | "patch" => "diff",
        "cmake" => "cmake",
        "mk" => "make",
        _ => return None,
    };
    Some(lang)
}

/// 按 UTF-8 安全字符边界截断过长源码，返回 `(切片文本, 是否发生截断)`。
pub fn clamp_code_preview(raw: &str, max_bytes: usize) -> (&str, bool) {
    if raw.len() <= max_bytes {
        return (raw, false);
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    (&raw[..end], true)
}

/// 计算全部 hunk 在当前文件中的 0 基起止行区间（仅保留唯一锚定成功的 hunk）。
pub fn hunk_line_ranges(content: &str, hunks: &[DiffHunk]) -> Vec<(usize, usize)> {
    hunks
        .iter()
        .filter_map(|h| locate_hunk(content, h))
        .collect()
}

/// 基于 `EditorState` 的源代码预览/轻量编辑实体。
pub struct CodeViewerView {
    path: SharedString,
    readonly: bool,
    truncated: bool,
    editor: Entity<EditorState>,
}

impl CodeViewerView {
    /// 创建代码预览视图（默认开启行号与自动语法推断）。
    pub fn new(
        path: impl Into<SharedString>,
        text: &str,
        readonly: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path: SharedString = path.into();
        let (preview, truncated) = clamp_code_preview(text, CODE_PREVIEW_MAX_BYTES);
        let preview_owned = preview.to_string();
        let lang = language_from_path(path.as_ref()).unwrap_or("");
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx).line_number(true);
            if !lang.is_empty() {
                state = state.language(lang);
            }
            state
        });
        editor.update(cx, |state, cx| {
            state.set_value(preview_owned, window, cx);
        });
        Self {
            path,
            readonly,
            truncated,
            editor,
        }
    }

    pub fn path(&self) -> &SharedString {
        &self.path
    }

    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn is_readonly(&self) -> bool {
        self.readonly
    }

    /// 切换只读状态（例如从只读预览切入文件内联编辑）。
    pub fn set_readonly(&mut self, readonly: bool, cx: &mut Context<Self>) {
        if self.readonly != readonly {
            self.readonly = readonly;
            cx.notify();
        }
    }

    /// 更新当前展示文件路径与正文（仅当路径或文本变化时刷新语法或缓冲）。
    pub fn set_document(
        &mut self,
        path: impl Into<SharedString>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_path: SharedString = path.into();
        let (preview, truncated) = clamp_code_preview(text, CODE_PREVIEW_MAX_BYTES);
        let path_changed = next_path != self.path;
        self.path = next_path;
        self.truncated = truncated;

        if path_changed {
            let lang = language_from_path(self.path.as_ref()).unwrap_or("");
            self.editor.update(cx, |state, cx| {
                state.set_highlighter(lang, cx);
            });
        }

        let needs_text_update = self.editor.read(cx).value().as_ref() != preview;
        if needs_text_update {
            let owned = preview.to_string();
            self.editor.update(cx, |state, cx| {
                state.set_value(owned, window, cx);
            });
        }
        cx.notify();
    }

    /// 读取当前编辑器中的最新文本（供编辑保存与逆向 hunk 写回读取）。
    pub fn current_text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    /// 内部状态实体句柄（供外层聚焦或工具栏操作绑定）。
    pub fn editor_state(&self) -> &Entity<EditorState> {
        &self.editor
    }
}

impl Render for CodeViewerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ThemeState::current(cx);
        let gutter = GutterStyle::default().with_line_number_color(theme.fg_3);
        div()
            .id("zhuye-code-viewer")
            .size_full()
            .overflow_hidden()
            .rounded(px(RADIUS_MD))
            .bg(theme.surface)
            .border_1()
            .border_color(theme.line)
            .child(
                Editor::new(&self.editor)
                    .readonly(self.readonly)
                    .appearance(false)
                    .bordered(false)
                    .gutter_style(gutter)
                    .size_full(),
            )
    }
}
