//! 统一 Diff 按文件分段与默认折叠的懒加载状态辅助（供 `DiffViewerView` 与检查器变更列表复用）。

use gpui_kit::component::diff::{
    Diff, DiffChangeIndicator, DiffFile, DiffHoverHighlight, DiffHunkSeparator, DiffInlineUnit,
    DiffMode, DiffState,
};
use gpui_kit::{App, AppContext as _, Entity};

/// 超过该行数不做语法高亮（性能护栏）。
pub const DIFF_INLINE_HIGHLIGHT_MAX_LINES: usize = 2000;

/// 单个变更文件的解析快照、增删统计与按需懒加载的 `DiffState`。
#[derive(Clone)]
pub struct DiffFileSection {
    pub path: String,
    pub added: usize,
    pub removed: usize,
    pub is_binary: bool,
    pub visual_lines: usize,
    file: DiffFile,
    state: Option<Entity<DiffState>>,
}

impl DiffFileSection {
    /// 将 `DiffFile` 解析结果转换为带统计信息的按文件分段集合。
    pub fn from_diff_files(files: Vec<DiffFile>) -> Vec<Self> {
        files
            .into_iter()
            .map(|file| {
                let path = file.path().to_string();
                let added = file.additions();
                let removed = file.deletions();
                let is_binary = file.is_binary();
                let visual_lines = file.source_lines().count().max(added + removed + 4);
                Self {
                    path,
                    added,
                    removed,
                    is_binary,
                    visual_lines,
                    file,
                    state: None,
                }
            })
            .collect()
    }

    /// 归一化路径 key（剥除可能残留的 `a/` / `b/` git 前缀）。
    pub fn match_key(path: &str) -> &str {
        path.strip_prefix("a/")
            .or_else(|| path.strip_prefix("b/"))
            .unwrap_or(path)
    }

    /// 展开文件时按需构建或复用该文件的单文件 `DiffState`。
    pub fn ensure_state(&mut self, split_mode: bool, cx: &mut App) -> Entity<DiffState> {
        if let Some(state) = &self.state {
            return state.clone();
        }
        let mode = if split_mode {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        let file = self.file.clone();
        let state = cx.new(|cx| {
            DiffState::new(vec![file], cx)
                .with_mode(mode)
                .with_inline_unit(Some(DiffInlineUnit::Word))
                .with_inline_max_line_length(1000)
                .with_syntax_max_line_length(1000)
        });
        self.state = Some(state.clone());
        state
    }

    /// 同步分栏模式到已构造的 `DiffState`。
    pub fn sync_mode(&self, split_mode: bool, cx: &mut App) {
        let Some(state) = &self.state else {
            return;
        };
        let mode = if split_mode {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        state.update(cx, |st, cx| st.set_mode(mode, cx));
    }

    /// 计算展开区中虚拟化 `Diff` 列表的显式视口高度，避免外层滚动容器将其压塌为 0px。
    pub fn viewport_height(&self, max_h: f32) -> f32 {
        ((self.visual_lines as f32) * 20.0 + 32.0).clamp(112.0, max_h)
    }
}

/// 构造统一配置好的 `gpui-kit::Diff` 元素。
pub fn build_gpui_diff_element(
    state: &Entity<DiffState>,
    header_visible: bool,
    enable_syntax: bool,
) -> Diff {
    Diff::new(state)
        .line_number(true)
        .syntax_highlight(enable_syntax)
        .header_visible(header_visible)
        .sticky_header(header_visible)
        .hover_highlight(DiffHoverHighlight::Line)
        .hunk_separator(DiffHunkSeparator::Metadata)
        .change_indicator(DiffChangeIndicator::Signs)
        .change_background(true)
}
