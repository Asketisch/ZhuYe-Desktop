//! extensions 子域。

pub mod browser_runtime_card;
pub mod distill_model_box;
pub mod playwright_cli_card;
pub mod plugin_config_form;
pub mod plugin_profile_card;
pub mod plugin_wasm_card;
pub mod plugins_tab;
#[cfg(all(test, feature = "test-support"))]
mod plugins_tests;
pub mod release_plugins_card;
pub mod remote_connect_card;
#[cfg(all(test, feature = "test-support"))]
mod remote_connect_card_tests;
pub mod skills_tab;
#[cfg(all(test, feature = "test-support"))]
mod visibility_tests;
