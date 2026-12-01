//! Wave 1 对话工作区组件模块（主页英雄态 / 回合分组 / 消息流 / 交互接管 / 主聊容器）。

pub mod activity;
pub mod chat_ops;
pub mod chat_view;
pub mod home;
pub mod message_list;
pub mod message_rows;
pub mod queue_strip;
pub mod takeover_question;
pub mod takeovers;
pub mod turn_changes;

pub use chat_view::ChatView;
pub use home::HomeHeroView;
pub use message_list::MessageListView;
pub use takeovers::TakeoversView;
