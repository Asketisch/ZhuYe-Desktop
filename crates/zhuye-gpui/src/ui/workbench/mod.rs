//! Workbench 工作区全屏页面视图集合（文件树/代码编辑/LSP、Git 工作流/Worktree、受控浏览器与端口预览）。

pub mod browser_panel;
pub(crate) mod browser_panel_bars;
pub mod files_ops;
pub mod files_page;
pub mod files_tree;
pub mod git_changes;
pub mod git_ops;
pub mod git_page;
pub mod git_worktrees;

pub use browser_panel::BrowserPanelView;
pub use files_page::FilesPageView;
pub use git_page::GitPageView;
pub use git_worktrees::GitWorktreeSection;
