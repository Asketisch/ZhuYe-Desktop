//! messages 子域。

pub(crate) mod message_items;
pub mod message_list;
pub(crate) mod message_notices;
pub mod message_rows;
pub mod question_card;
#[cfg(all(test, feature = "test-support"))]
mod question_card_tests;
pub mod queue_strip;
pub mod scroll_follow;
pub mod turn_changes;
