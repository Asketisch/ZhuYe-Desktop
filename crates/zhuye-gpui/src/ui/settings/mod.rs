//! 系统设置与配置中心（模型组 / 通用 / 外观 / 个性化 / 行为安全 / 内嵌扩展与高级 TOML）。

pub mod groups_ops;
pub mod groups_section;
pub mod nav_sidebar;
pub mod sections;
pub mod sections_agent;
pub mod view;

pub use groups_section::GroupsSectionView;
pub use view::SettingsView;
