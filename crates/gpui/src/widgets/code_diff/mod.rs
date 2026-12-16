//! 代码浏览与 Unified / Split Diff 审查控件族。

pub mod code_view;
pub mod diff_files;
pub mod diff_view;

pub use code_view::{
    CODE_PREVIEW_MAX_BYTES, CodeViewerView, clamp_code_preview, hunk_line_ranges,
    language_from_path,
};
pub use diff_files::{DIFF_INLINE_HIGHLIGHT_MAX_LINES, DiffFileSection, build_gpui_diff_element};
pub use diff_view::{
    DiffViewerView, extract_review_hunks, parse_patch_files, revert_all_hunks, revert_single_hunk,
};
