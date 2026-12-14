//! Wave 1 对话工作区组件模块（主页英雄态 / 回合分组 / 消息流 / 交互接管 / 主聊容器）。

pub mod activity;
pub(crate) mod chat_header;
pub mod chat_ops;
mod chat_remote;
pub mod chat_view;
pub mod home;
pub mod messages;
pub mod takeover;

#[cfg(all(test, feature = "test-support"))]
mod background_strip_tests;
#[cfg(all(test, feature = "test-support"))]
mod chat_send_tests;
#[cfg(all(test, feature = "test-support"))]
mod chat_ux_tests;

pub use activity::{activity_rows, activity_summary};
pub use chat_view::ChatView;
pub use home::HomeHeroView;
pub use message_list::MessageListView;
pub(crate) use messages::message_items;
pub use messages::{
    message_list, message_rows, question_card, queue_strip, scroll_follow, turn_changes,
};
pub use takeover::{takeover_elicitation, takeover_question, takeovers};
pub use takeovers::TakeoversView;
