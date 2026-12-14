//! Knowledge 知识与能力扩展视图族（记忆/笔记、模型能力与切换、提示词、MCP、技能与插件市场、权限安全）。

pub mod browser_runtime_card;
pub mod code_search_card;
pub mod distill_model_box;
pub mod marketplace_candidates;
pub mod marketplace_ops;
pub mod marketplace_page;
pub mod marketplace_page_tabs;
pub mod marketplace_release_ops;
pub mod marketplace_tab;
pub mod mcp;
pub mod memory_notes;
pub mod memory_ops;
pub mod memory_page;
pub mod memory_preferences;
pub mod models_page;
#[cfg(all(test, feature = "test-support"))]
mod models_prompts_tests;
pub mod permissions_page;
pub mod playwright_cli_card;
pub mod plugin_config_form;
pub mod plugin_profile_card;
pub mod plugins_tab;
pub mod prompts_page;
pub mod release_plugins_card;
pub mod skills_tab;

#[cfg(all(test, feature = "test-support"))]
mod mirror_prefs_tests;
#[cfg(all(test, feature = "test-support"))]
mod plugins_tests;
#[cfg(all(test, feature = "test-support"))]
mod preferences_tests;

pub use marketplace_page::{MarketplacePageView, MarketplaceTab};
pub use mcp::{mcp_oauth_ui, mcp_page, mcp_tabs};
pub use mcp_page::McpPageView;
pub use memory_page::MemoryPageView;
pub use models_page::ModelsPageView;
pub use permissions_page::PermissionsPageView;
pub use prompts_page::PromptsPageView;
