//! 系统设置与配置中心（模型组 / 通用 / 外观 / 个性化 / 行为安全 / 内嵌扩展与高级 TOML）。

pub mod groups_auth_modal;
pub mod groups_credentials;
pub mod groups_detail;
pub mod groups_models_list;
pub mod groups_ops;
pub mod groups_presets;
pub mod groups_section;
pub mod groups_sidebar;
pub mod groups_variants;
pub mod model_dialog;
pub mod nav_sidebar;
pub mod prompts_preview;
mod prompts_preview_catalog;
mod prompts_preview_detail;
pub mod provider_icons;
pub mod routing_panel;
pub mod routing_state;
pub mod sections;
pub mod sections_agent;
pub mod sections_ast;
pub mod settings_ops;
pub mod view;

#[cfg(all(test, feature = "test-support"))]
mod groups_auth_tests;
#[cfg(all(test, feature = "test-support"))]
mod groups_picker_tests;
#[cfg(all(test, feature = "test-support"))]
mod groups_presets_tests;
#[cfg(all(test, feature = "test-support"))]
mod groups_tests;
#[cfg(all(test, feature = "test-support"))]
mod prompts_preview_tests;
#[cfg(all(test, feature = "test-support"))]
mod routing_panel_tests;

pub use groups_section::GroupsSectionView;
pub use view::SettingsView;
