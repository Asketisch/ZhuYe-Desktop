//! submit 子域。

#[cfg(all(test, feature = "test-support"))]
mod composer_paste_tests;
pub mod composer_submit;
pub mod paste;
pub mod slash;
pub mod slash_popup;
#[cfg(all(test, feature = "test-support"))]
mod slash_prompt_tests;
pub mod submit_plan;
pub mod worktree_submit;
