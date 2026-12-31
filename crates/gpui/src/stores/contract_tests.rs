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
    assert!(events.len() >= 66, "unexpectedly small event contract set");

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
    assert_eq!(state.turns()[0].status, TurnRunStatus::Streaming);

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
    assert_eq!(state.turns()[0].status, TurnRunStatus::Aborted);
}

#[test]
fn turn_rewound_truncates_strictly_before_matching_rollout_or_sub_id() {
    let mut state = AgentState::new();
    let r1 = TurnId::new().to_string();
    let r2 = TurnId::new().to_string();
    state.push_turn_for_test(Turn {
        id: "s1".into(),
        rollout_id: Some(r1),
        items: Vec::new(),
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    });
    state.push_turn_for_test(Turn {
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
    assert_eq!(state.turns().len(), 1);
    assert_eq!(state.turns()[0].id, "s1");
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
    assert_eq!(state.tokens().unwrap().session_total, 150);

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
    assert_eq!(state.tokens().unwrap().session_total, 150);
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

    let items = &state.turns()[0].items;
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
                source_role: None,
                source_session_id: None,
            }),
        ),
    );
    assert!(state.pending_approvals().is_empty());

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
    assert_eq!(state.pending_questions().len(), 1);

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
                tool_name: None,
            }),
        ),
    );
    assert_eq!(state.pending_questions().len(), 1);
}

#[gpui_kit::test]
fn agent_store_and_headless_runtime_notify_listeners(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    cx.update(|cx| {
        gpui_kit::init(cx);
        let agent = zhuye_desktop_host::state::MinimalAgent::new_empty_isolated();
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
        assert_eq!(read.state().turns().len(), 1);
        assert!(matches!(
            &read.state().turns()[0].items[0],
            TurnItem::AssistantText { text, streaming: true } if text == "GPUI ready"
        ));
    });
}

#[test]
fn tool_call_end_local_only_network_error_emits_actionable_toast() {
    let mut state = AgentState::default();
    let ev = Event::new(
        "t-net",
        EventMsg::ToolCallEnd(zhuye_protocol::event_msg::ToolCallEndEvent {
            call_id: "c-npm".into(),
            output: zhuye_protocol::ToolOutput {
                content: vec![zhuye_protocol::ContentBlock::text(
                    "npm error code EPERM\nnpm error FetchError: request failed",
                )],
                is_error: true,
                metadata: serde_json::json!({
                    "exit_code": 1,
                    "network_restriction": "local_only"
                }),
                elapsed_ms: 42,
            },
            is_error: true,
            elapsed_ms: 42,
            child_id: None,
            args: None,
            tool_name: None,
        }),
    );
    let effects = reduce_event(&mut state, &ev);
    assert!(
        effects.toasts.iter().any(|t| {
            t.kind == crate::stores::types::ToastKind::Warn
                && t.i18n_key == Some("sandbox.netBlockedHint")
        }),
        "local_only EPERM 错误必须提示用户检查沙箱出站网络设置或切换完全访问: {:?}",
        effects.toasts
    );
}

#[test]
fn ask_user_question_timeout_tool_end_clears_pending_questions() {
    let mut state = AgentState::default();
    let start = Event::new(
        "t-q-timeout",
        EventMsg::ToolCallBegin(zhuye_protocol::event_msg::ToolCallBeginEvent {
            call_id: "call_q1".into(),
            tool_name: "ask_user_question".into(),
            args: serde_json::json!({}),
            child_id: None,
        }),
    );
    reduce_event(&mut state, &start);
    let ask = Event::new(
        "t-q-timeout",
        EventMsg::AskUserQuestion(zhuye_protocol::event_msg::AskUserQuestionEvent {
            request_id: "req_q1".into(),
            questions: vec![zhuye_protocol::Question {
                header: "风格".into(),
                question: "选择主题".into(),
                options: vec![],
                multi_select: false,
            }],
        }),
    );
    reduce_event(&mut state, &ask);
    assert!(!state.pending_questions().is_empty());

    let timeout_end = Event::new(
        "t-q-timeout",
        EventMsg::ToolCallEnd(zhuye_protocol::event_msg::ToolCallEndEvent {
            call_id: "call_q1".into(),
            output: zhuye_protocol::ToolOutput {
                content: vec![zhuye_protocol::ContentBlock::text(
                    "tool 'ask_user_question' timed out after 120001ms",
                )],
                is_error: true,
                metadata: serde_json::json!({ "timeout_ms": 120000 }),
                elapsed_ms: 120001,
            },
            is_error: true,
            elapsed_ms: 120001,
            child_id: None,
            args: None,
            tool_name: None,
        }),
    );
    reduce_event(&mut state, &timeout_end);
    assert!(
        state.pending_questions().is_empty(),
        "ask_user_question 超时结束后必须自动隐藏问题选项卡"
    );
}

#[test]
fn token_count_preserves_last_call_metrics_across_turn_total_and_zero_cache() {
    let mut state = AgentState::new();
    let call = |input, cached, cache_write, output, total, turn_total| {
        Event::new(
            "s-cache",
            EventMsg::TokenCount(TokenCountEvent {
                input_tokens: input,
                output_tokens: output,
                cached_tokens: cached,
                cache_write_tokens: cache_write,
                total_tokens: total,
                cost_usd: None,
                provider: Some("openai".into()),
                credential_label: None,
                model: Some("MiniMax-M3.1-Flash".into()),
                turn_total,
            }),
        )
    };

    reduce_event(&mut state, &call(10_000, 9_000, 0, 100, 10_100, false));
    let tk = state.tokens().unwrap();
    assert_eq!(tk.current_context_input(), 10_000);
    assert_eq!(tk.current_cache_metrics(), (9_000, 10_000, true));

    // 第 2 次调用未命中缓存时，不得回退到旧 turn.cached。
    reduce_event(&mut state, &call(12_000, 0, 0, 80, 12_080, false));
    let tk = state.tokens().unwrap();
    assert_eq!(tk.last_call_cached, Some(0));
    assert_eq!(tk.current_context_input(), 12_000);
    assert_eq!(tk.current_cache_metrics(), (0, 12_000, true));

    // 第 3 次调用重新命中缓存，随后收到 turn_total 累计事件。
    reduce_event(&mut state, &call(13_000, 12_000, 500, 50, 13_050, false));
    reduce_event(&mut state, &call(35_000, 21_000, 500, 230, 35_230, true));
    let tk = state.tokens().unwrap();
    assert_eq!(tk.turn.input, 35_000);
    assert_eq!(tk.turn.cached, 21_000);
    assert_eq!(tk.current_context_input(), 13_000);
    assert_eq!(tk.current_cache_metrics(), (12_000, 13_000, true));
    assert_eq!(tk.last_call_cache_write, Some(500));
}

#[test]
fn token_count_repairs_unfolded_cache_segments() {
    let mut state = AgentState::new();
    let ev = Event::new(
        "s-unfolded",
        EventMsg::TokenCount(TokenCountEvent {
            input_tokens: 1_000,
            output_tokens: 100,
            cached_tokens: 9_000,
            cache_write_tokens: 500,
            total_tokens: 1_100,
            cost_usd: None,
            provider: Some("openai".into()),
            credential_label: None,
            model: Some("relay/model".into()),
            turn_total: false,
        }),
    );
    reduce_event(&mut state, &ev);
    let tk = state.tokens().unwrap();
    assert_eq!(tk.last_call_input, 10_500);
    assert_eq!(tk.last_call_cached, Some(9_000));
    assert_eq!(tk.last_call_cache_write, Some(500));
    assert_eq!(tk.session_total, 10_600);
    assert_eq!(tk.current_cache_metrics(), (9_000, 10_500, true));
}

#[test]
fn plugins_configured_and_plugin_state_update_capabilities_and_reset() {
    let mut state = AgentState::new();
    let sample = |profile: &str, active: &[&str]| zhuye_protocol::PluginsConfiguredEvent {
        profile: profile.into(),
        active_plugins: active.iter().map(|s| (*s).to_string()).collect(),
        disabled_plugins: vec![],
        bundled_plugins: vec![zhuye_protocol::BundledPluginStatus {
            name: "plan-mode".into(),
            default_enabled: true,
            enabled: profile == "standard",
            disabled_explicitly: false,
        }],
        ui_hints: vec![],
    };
    reduce_event(
        &mut state,
        &Event::new(
            "",
            EventMsg::PluginsConfigured(sample("standard", &["plan-mode"])),
        ),
    );
    assert_eq!(
        state.plugin_capabilities().map(|p| p.profile.as_str()),
        Some("standard")
    );
    reduce_event(
        &mut state,
        &Event::new("q-1", EventMsg::PluginState(sample("pure", &[]))),
    );
    assert_eq!(
        state.plugin_capabilities().map(|p| p.profile.as_str()),
        Some("pure")
    );
    state.reset_for_test("auto");
    assert!(state.plugin_capabilities().is_none());
}
