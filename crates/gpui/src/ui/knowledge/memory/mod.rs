//! memory 子域。

pub mod memory_notes;
pub mod memory_ops;
pub mod memory_page;
pub mod memory_preferences;
#[cfg(all(test, feature = "test-support"))]
mod preferences_tests;
