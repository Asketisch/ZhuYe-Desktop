//! dialogs 子域。

pub mod about_dialog;
pub mod import_dialog;
#[cfg(all(test, feature = "test-support"))]
mod import_dialog_fixtures;
pub(super) mod import_dialog_parts;
pub(super) mod import_dialog_state;
#[cfg(all(test, feature = "test-support"))]
mod import_dialog_tests;
pub(super) mod ssh_workspace_async;
#[cfg(all(test, feature = "test-support"))]
mod ssh_workspace_bootstrap_tests;
pub mod ssh_workspace_dialog;
pub(super) mod ssh_workspace_dir;
pub(super) mod ssh_workspace_state;
#[cfg(all(test, feature = "test-support"))]
mod ssh_workspace_tests;
pub mod tailscale_workspace_dialog;
pub(super) mod tailscale_workspace_tabs;
