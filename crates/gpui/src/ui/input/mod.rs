//! 输入区与 Composer 控件集合（斜杠引擎 / @引用与加号弹层 / 顶部底栏选择器 / 主输入卡）。

pub mod composer;
pub mod composer_bar;
pub mod composer_draft;
pub mod composer_run_btn;
pub mod composer_top_bar;
pub mod pickers;
pub mod plus_menu;
pub mod popovers;
pub mod submit;

#[cfg(all(test, feature = "test-support"))]
mod composer_draft_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_run_btn_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_send_tests;
#[cfg(all(test, feature = "test-support"))]
mod composer_tests;

pub use composer::ComposerView;
pub use pickers::{
    context_pill, full_access_dialog, picker_popups, prompt_picker_popup, prompt_picker_state,
};
pub use submit::{composer_submit, paste, slash, slash_popup, submit_plan, worktree_submit};
