//! 系统设置与配置中心（模型组 / 通用 / 外观 / 个性化 / 行为安全 / 内嵌扩展与高级 TOML）。

pub mod groups;
pub mod model_dialog;
pub mod nav_sidebar;
pub mod prompts_preview;
pub mod provider_icons;
pub mod routing;
pub mod sections;
pub mod settings_ops;
pub mod view;

pub use groups::{
    groups_auth_modal, groups_credentials, groups_detail, groups_models_list, groups_ops,
    groups_presets, groups_section, groups_sidebar, groups_variants,
};
pub use groups_section::GroupsSectionView;
use prompts_preview::{prompts_preview_catalog, prompts_preview_detail};
pub use routing::{routing_panel, routing_state};
pub use sections::{sections_agent, sections_ast};
pub use view::SettingsView;
