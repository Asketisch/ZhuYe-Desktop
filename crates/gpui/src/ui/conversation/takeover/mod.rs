//! takeover 子域。

pub mod approval_chrome;
pub mod takeover_elicitation;
#[cfg(all(test, feature = "test-support"))]
mod takeover_elicitation_tests;
pub mod takeover_question;
pub mod takeovers;
