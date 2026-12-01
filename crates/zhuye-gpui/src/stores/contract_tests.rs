//! 协议契约全覆盖回放测试与状态机关键不变量验证。

use serde_json::Value;
use zhuye_protocol::event_msg::{
    AgentMessageDelta, ApprovalKind, ApprovalRequestEvent, AskUserQuestionEvent, EventMsg,
    ThinkingDelta, ThinkingDeltaKind, TokenCountEvent, TurnAbortedEvent, TurnRewoundEvent,
};
use zhuye_protocol::{AbortReason, Event, PlanId, Question, QuestionOption, RiskLevel, TurnId};

use crate::stores::reducer::reduce_event;
use crate::stores::types::{AgentState, Turn, TurnItem, TurnRunStatus};

#[test]
fn contract_events_json_all_variants_reduce_cleanly() {
    let raw = include_str!("../../../../tests/contracts/events.json");
    let root: Value = serde_json::from_str(raw).expect("events.json must parse");
    let events = root["events"].as_object().expect("events map");
    assert!(events.len() >= 55, "unexpectedly small event contract set");

    let mut state = AgentState::new();
    for (name, payload) in events {
        let msg: EventMsg = serde_json::from_value(payload.clone())
            .unwrap_or_else(|e| panic!("failed to deserialize contract event `{name}`: {e}"));
        let event = Event::new("sub-contract", msg);
        let _effects = reduce_event(&mut state, &event);
    }
}

#[test]
fn turn_aborted_falls_back_to_latest_streaming_turn() {
    let mut state = AgentState::new();
    let sub = "sub-1".to_string();
    reduce_event(
        &mut state,
        &Event::new(
            &sub,
            EventMsg::AgentMessageDelta(AgentMessageDelta {
                delta: "partial".into(),
            }),
        ),
    );
    assert_eq!(state.turns[0].status, TurnRunStatus::Streaming);

    // 模拟空闲期中断带上全新的 TurnId
    reduce_event(
        &mut state,
        &Event::new(
            "unrelated-interrupt-sub",
            EventMsg::TurnAborted(TurnAbortedEvent {
                turn_id: TurnId::new(),
                reason: AbortReason::UserInterrupt,
            }),
        ),
    );
    assert_eq!(state.turns[0].status, TurnRunStatus::Aborted);
}

#[test]
fn turn_rewound_truncates_strictly_before_matching_rollout_or_sub_id() {
    let mut state = AgentState::new();
    let r1 = TurnId::new().to_string();
    let r2 = TurnId::new().to_string();
    state.turns.push(Turn {
        id: "s1".into(),
        rollout_id: Some(r1),
        items: Vec::new(),
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    });
    state.turns.push(Turn {
        id: "s2".into(),
        rollout_id: Some(r2.clone()),
        items: Vec::new(),
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    });

    reduce_event(
        &mut state,
        &Event::new(
            "",
            EventMsg::TurnRewound(TurnRewoundEvent {
                to_turn_id: Some(r2),
                truncated_after: 1,
            }),
        ),
    );
    assert_eq!(state.turns.len(), 1);
    assert_eq!(state.turns[0].id, "s1");
}

#[test]
fn token_count_turn_total_does_not_double_count_session_totals() {
    let mut state = AgentState::new();
    let per_call = TokenCountEvent {
        input_tokens: 100,
        output_tokens: 50,
        cached_tokens: 20,
        cache_write_tokens: 0,
        total_tokens: 150,
        cost_usd: Some(0.01),
        provider: Some("anthropic".into()),
        credential_label: Some("default".into()),
        model: Some("anthropic/claude".into()),
        turn_total: false,
    };
    reduce_event(
        &mut state,
        &Event::new("s1", EventMsg::TokenCount(per_call)),
    );
    assert_eq!(state.tokens.as_ref().unwrap().session_total, 150);

    let turn_total = TokenCountEvent {
        input_tokens: 100,
        output_tokens: 50,
        cached_tokens: 20,
        cache_write_tokens: 0,
        total_tokens: 150,
        cost_usd: Some(0.01),
        provider: None,
        credential_label: None,
        model: None,
        turn_total: true,
    };
    reduce_event(
        &mut state,
        &Event::new("s1", EventMsg::TokenCount(turn_total)),
    );
    assert_eq!(state.tokens.as_ref().unwrap().session_total, 150);
}

#[test]
fn thinking_delta_splits_on_variant_switch_and_closes_timing_on_text() {
    let mut state = AgentState::new();
    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::ThinkingDelta(ThinkingDelta {
                delta: "raw thought".into(),
                kind: ThinkingDeltaKind::Raw,
            }),
        ),
    );
    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::ThinkingDelta(ThinkingDelta {
                delta: "summary thought".into(),
                kind: ThinkingDeltaKind::Summary,
            }),
        ),
    );
    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::AgentMessageDelta(AgentMessageDelta {
                delta: "hello".into(),
            }),
        ),
    );

    let items = &state.turns[0].items;
    assert_eq!(items.len(), 3);
    assert!(matches!(
        &items[0],
        TurnItem::Thinking {
            variant: ThinkingDeltaKind::Raw,
            ended_at: Some(_),
            ..
        }
    ));
    assert!(matches!(
        &items[1],
        TurnItem::Thinking {
            variant: ThinkingDeltaKind::Summary,
            ended_at: Some(_),
            ..
        }
    ));
}

#[test]
fn approval_ignores_plan_and_tool_end_preserves_pending_questions() {
    let mut state = AgentState::new();
    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::ApprovalRequest(ApprovalRequestEvent {
                request_id: "plan-req".into(),
                kind: ApprovalKind::Plan {
                    plan_id: PlanId::new(),
                    summary: "Plan".into(),
                },
                risk: RiskLevel::Low,
            }),
        ),
    );
    assert!(state.pending_approvals.is_empty());

    let q = Question::new(
        "Lang",
        "Pick one",
        vec![
            QuestionOption {
                label: "Rust".into(),
                description: "Fast".into(),
                preview: None,
            },
            QuestionOption {
                label: "TS".into(),
                description: "Web".into(),
                preview: None,
            },
        ],
        false,
    )
    .unwrap();
    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::AskUserQuestion(AskUserQuestionEvent::new("q1", vec![q])),
        ),
    );
    assert_eq!(state.pending_questions.len(), 1);

    reduce_event(
        &mut state,
        &Event::new(
            "s1",
            EventMsg::ToolCallEnd(zhuye_protocol::event_msg::ToolCallEndEvent {
                call_id: "c1".into(),
                output: zhuye_protocol::ToolOutput {
                    content: vec![],
                    is_error: false,
                    metadata: serde_json::Value::Null,
                    elapsed_ms: 5,
                },
                is_error: false,
                elapsed_ms: 5,
                child_id: None,
                args: None,
            }),
        ),
    );
    assert_eq!(state.pending_questions.len(), 1);
}

#[gpui_kit::test]
fn agent_store_and_headless_runtime_notify_listeners(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    cx.update(|cx| {
        gpui_kit::init(cx);
        let agent = zhuye_desktop_host::state::MinimalAgent::new_empty();
        let runtime = crate::app::HostRuntime::boot_for_test(agent.clone(), cx).unwrap();
        let store = cx.new(|_| crate::stores::AgentStore::new());
        cx.set_global(crate::stores::AgentStoreHandle(store.clone()));

        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "sub-gpui",
                    EventMsg::AgentMessageDelta(AgentMessageDelta {
                        delta: "GPUI ready".into(),
                    }),
                )],
                false,
                &runtime.agent,
                cx,
            );
        });

        let read = store.read(cx);
        assert_eq!(read.state.turns.len(), 1);
        assert!(matches!(
            &read.state.turns[0].items[0],
            TurnItem::AssistantText { text, streaming: true } if text == "GPUI ready"
        ));
    });
}
