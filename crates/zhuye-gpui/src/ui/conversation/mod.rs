//! Wave 1 对话工作区组件模块（主页英雄态 / 回合分组 / 消息流 / 交互接管 / 主聊容器）。

pub mod activity;
pub mod activity_rows;
pub mod activity_summary;
pub mod background_strip;
pub(crate) mod chat_header;
pub mod chat_ops;
pub mod chat_view;
pub mod home;
pub(crate) mod message_items;
pub mod message_list;
pub mod message_rows;
pub mod question_card;
pub mod queue_strip;
pub mod scroll_follow;
pub mod takeover_elicitation;
pub mod takeover_question;
pub mod takeovers;
pub mod turn_changes;

#[cfg(all(test, feature = "test-support"))]
mod activity_tests;
#[cfg(all(test, feature = "test-support"))]
mod background_strip_tests;
#[cfg(all(test, feature = "test-support"))]
mod chat_send_tests;
#[cfg(all(test, feature = "test-support"))]
mod chat_ux_tests;
#[cfg(all(test, feature = "test-support"))]
mod question_card_tests;
#[cfg(all(test, feature = "test-support"))]
mod takeover_elicitation_tests;

pub use chat_view::ChatView;
pub use home::HomeHeroView;
pub use message_list::MessageListView;
pub use takeovers::TakeoversView;
