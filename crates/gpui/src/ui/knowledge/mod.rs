//! Knowledge 知识与能力扩展视图族（记忆/笔记、模型能力与切换、提示词、MCP、技能与插件市场、权限安全）。

pub mod extensions;
pub mod marketplace;
pub mod mcp;
pub mod memory;
pub mod models_prompts;
pub mod permissions_page;

#[cfg(all(test, feature = "test-support"))]
mod mirror_prefs_tests;

pub use extensions::{
    browser_runtime_card, code_search_card, distill_model_box, playwright_cli_card,
    plugin_config_form, plugin_profile_card, plugins_tab, release_plugins_card,
    remote_connect_card, skills_tab,
};
pub use marketplace::{
    marketplace_candidates, marketplace_ops, marketplace_page, marketplace_page_tabs,
    marketplace_release_ops, marketplace_tab,
};
pub use marketplace_page::{MarketplacePageView, MarketplaceTab};
pub use mcp::{mcp_oauth_ui, mcp_page, mcp_tabs};
pub use mcp_page::McpPageView;
pub use memory::{memory_notes, memory_ops, memory_page, memory_preferences};
pub use memory_page::MemoryPageView;
pub use models_page::ModelsPageView;
pub use models_prompts::{models_page, prompts_page};
pub use permissions_page::PermissionsPageView;
pub use prompts_page::PromptsPageView;
