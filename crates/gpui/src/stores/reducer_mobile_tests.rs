//! 移动端远程输入回显事件（`EventMsg::Custom("zhuye.remote_user_input")`）归约测试。

use zhuye_protocol::{CustomEvent, Event, EventMsg, TurnId, TurnStartedEvent};

use super::reducer::reduce_event;
use super::types::{AgentState, TurnItem};

#[test]
fn remote_user_input_custom_event_renders_once_and_merges_with_turn_started() {
    let mut state = AgentState::default();
    let echo = Event::new(
        "mob-1",
        EventMsg::Custom(CustomEvent {
            kind: "zhuye.remote_user_input".to_string(),
            payload: serde_json::json!({
                "submission_id": "mob-1",
                "text": "修复移动端滚动条",
                "is_steer": false,
            }),
        }),
    );

    reduce_event(&mut state, &echo);
    // 幂等重复投递不得生成第二条用户气泡。
    reduce_event(&mut state, &echo);
    reduce_event(
        &mut state,
        &Event::new(
            "mob-1",
            EventMsg::TurnStarted(TurnStartedEvent {
                turn_id: TurnId::new(),
                user_message_id: None,
            }),
        ),
    );

    assert_eq!(state.current.turns.len(), 1);
    let user_items: Vec<_> = state.current.turns[0]
        .items
        .iter()
        .filter_map(|it| match it {
            TurnItem::UserText { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(user_items, vec!["修复移动端滚动条"]);
}
