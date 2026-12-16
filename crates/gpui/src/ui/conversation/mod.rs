//! Wave 1 对话工作区组件模块（主页英雄态 / 回合分组 / 消息流 / 交互接管 / 主聊容器）。

pub mod activity;
pub mod chat;
pub mod messages;
pub mod takeover;

pub use activity::{activity_rows, activity_summary};
pub(crate) use chat::chat_goal;
pub(crate) use chat::chat_header;
use chat::chat_remote;
pub use chat::{chat_ops, chat_view, home};
pub use chat_view::ChatView;
pub use home::HomeHeroView;
pub use message_list::MessageListView;
pub(crate) use messages::message_items;
pub(crate) use messages::message_notices;
pub use messages::{
    message_list, message_rows, question_card, queue_strip, scroll_follow, turn_changes,
};
pub use takeover::{takeover_elicitation, takeover_question, takeovers};
pub use takeovers::TakeoversView;
