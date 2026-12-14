//! groups 子域。

pub mod groups_auth_modal;
#[cfg(all(test, feature = "test-support"))]
mod groups_auth_tests;
pub mod groups_credentials;
pub mod groups_detail;
pub mod groups_models_list;
pub mod groups_ops;
#[cfg(all(test, feature = "test-support"))]
mod groups_picker_tests;
pub mod groups_presets;
#[cfg(all(test, feature = "test-support"))]
mod groups_presets_tests;
pub mod groups_section;
pub mod groups_sidebar;
#[cfg(all(test, feature = "test-support"))]
mod groups_tests;
pub mod groups_variants;
