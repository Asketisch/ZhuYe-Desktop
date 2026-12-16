//! chat 子域。

#[cfg(all(test, feature = "test-support"))]
mod background_strip_tests;
pub(crate) mod chat_goal;
pub(crate) mod chat_header;
pub mod chat_ops;
pub(super) mod chat_remote;
#[cfg(all(test, feature = "test-support"))]
mod chat_send_tests;
#[cfg(all(test, feature = "test-support"))]
mod chat_ux_tests;
pub mod chat_view;
pub mod home;
#[cfg(all(test, feature = "test-support"))]
mod scroll_and_goal_tests;
