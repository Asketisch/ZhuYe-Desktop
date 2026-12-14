//! 输入区与 Composer 控件集合（斜杠引擎 / @引用与加号弹层 / 顶部底栏选择器 / 主输入卡）。

pub mod composer;
pub mod composer_bar;
pub mod composer_draft;
pub mod composer_submit;
pub mod composer_top_bar;
pub mod context_pill;
pub mod full_access_dialog;
pub mod paste;
pub mod picker_popups;
pub mod pickers;
pub mod plus_menu;
pub mod popovers;
pub mod prompt_picker_popup;
pub mod prompt_picker_state;
pub mod slash;
pub mod slash_popup;
pub mod submit_plan;
mod workspace_picker;
pub mod worktree_submit;

#[cfg(all(test, feature = "test-support"))]
mod composer_draft_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_paste_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_send_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_tests;
#[cfg(all(test, feature = "test-support"))]
mod slash_prompt_tests;

pub use composer::ComposerView;
