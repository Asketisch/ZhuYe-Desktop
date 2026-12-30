//! 会话切换、单一重置事实源、跨会话队列隔离与后台运行态校准测试。

use gpui_kit::{AppContext as _, TestAppContext};
use zhuye_desktop_host::ScopedSessionEvent;
use zhuye_desktop_host::services::sessions::BindSessionOutput;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::{
    AgentMessageDelta, AskUserQuestionEvent, ErrorEvent, McpServerStartedEvent, McpTransportMirror,
    PromptListEvent, TurnCompleteEvent, TurnStartedEvent,
};
use zhuye_protocol::{
    ApprovalPolicy, Event, EventMsg, PromptSelection, Question, QuestionOption, SandboxPolicy,
    SessionConfiguredEvent, ThreadId, TokenUsage, TurnId, TurnStatus,
};

use crate::stores::agent::agent_ingest::WindowSessionBinding;

use crate::stores::AgentStore;
use crate::stores::policy::write_approval_policy;
use crate::stores::preferences::PreferencesStore;
use crate::stores::queue::{enqueue_message, select_queued_for_active_session};
use crate::stores::types::ToastKind;

fn sample_question_event(req_id: &str) -> Event {
    let q = Question::new(
        "Choice",
        "Pick one",
        vec![
            QuestionOption {
                label: "A".into(),
                description: "Opt A".into(),
                preview: None,
            },
            QuestionOption {
                label: "B".into(),
                description: "Opt B".into(),
                preview: None,
            },
        ],
        false,
    )
    .expect("valid question");
    Event::new(
        "sub-q",
        EventMsg::AskUserQuestion(AskUserQuestionEvent::new(req_id, vec![q])),
    )
}

#[gpui_kit::test]
fn switching_away_and_back_preserves_pending_question_and_resets_error_and_session(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        let agent = MinimalAgent::new_empty_isolated();
        let store = cx.new(|_| AgentStore::new());
        let sid_a = ThreadId::new().to_string();
        let sid_b = ThreadId::new().to_string();

        store.update(cx, |s, cx| {
            s.state_mut_for_test()
                .set_loaded_session_id_for_test(Some(sid_a.clone()));
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "sub-a",
                        EventMsg::SessionConfigured(SessionConfiguredEvent {
                            session_id: ThreadId::parse_str(&sid_a).unwrap(),
                            model: "model-a".into(),
                            provider: "prov-a".into(),
                            approval_policy: ApprovalPolicy::Auto,
                            sandbox_policy: SandboxPolicy::WorkspaceOnly,
                            context_window_size: Some(64_000),
                            protocol_version: 0,
                            capabilities: Vec::new(),
                        }),
                    ),
                    Event::new(
                        "sub-a",
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id: TurnId::new(),
                            user_message_id: None,
                        }),
                    ),
                    sample_question_event("req-a"),
                    Event::new(
                        "sub-a",
                        EventMsg::Error(ErrorEvent {
                            code: "E_A".into(),
                            message: "error on A".into(),
                            details: None,
                        }),
                    ),
                    Event::new(
                        "",
                        EventMsg::McpServerStarted(McpServerStartedEvent {
                            server: "fs".into(),
                            tool_count: 1,
                            tool_names: vec!["read".into()],
                            transport: McpTransportMirror::Stdio,
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );

            // 切到 B：必须托管 A 的提问，并清理 A 的 last_error 与 session 镜像，保留全局 MCP。
            s.clear_to_home(cx);
            assert!(
                s.state().last_error().is_none(),
                "clear_to_home 必须清除 last_error"
            );
            assert!(
                s.state().session().is_none(),
                "clear_to_home 必须清除 session 镜像"
            );
            assert_eq!(
                s.state().mcp_servers().len(),
                1,
                "全局 MCP 镜像应跨会话保留"
            );

            s.complete_session_bind(
                sid_b.clone(),
                BindSessionOutput {
                    permission_mode: "prompt".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            assert!(s.state().pending_questions().is_empty());
            assert_eq!(s.state().permission_mode(), "prompt");

            // 切回 A：恢复挂起提问，且宿主机权威 permission_mode 生效。
            s.complete_session_bind(
                sid_a.clone(),
                BindSessionOutput {
                    permission_mode: "plan".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            assert_eq!(s.state().pending_questions().len(), 1);
            assert_eq!(s.state().pending_questions()[0].id, "req-a");
            assert_eq!(s.state().permission_mode(), "plan");
        });
    });
}

#[gpui_kit::test]
fn queue_isolation_on_unbound_home_excludes_other_session_items(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = cx.new(|_| AgentStore::new());
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-bound".into()));
            enqueue_message(st, "msg-for-bound", vec![], None);

            s.clear_to_home(cx);
            enqueue_message(s.state_mut_for_test(), "msg-for-unbound", vec![], None);
            let visible = select_queued_for_active_session(s.state());
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].preview, "msg-for-unbound");
        });
    });
}

#[gpui_kit::test]
fn reconcile_background_clears_ghost_running_and_preserves_toasts(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let agent = MinimalAgent::new_empty_isolated();
        let store = cx.new(|_| AgentStore::new());
        let bg_id = ThreadId::new().to_string();
        store.update(cx, |s, cx| {
            s.push_toast(ToastKind::Info, "keep me".into(), cx);
            s.ingest_background_event(
                &bg_id,
                &Event::new(
                    "sub-bg",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id: TurnId::new(),
                        user_message_id: None,
                    }),
                ),
                cx,
            );
            assert_eq!(s.background_running_ids(), vec![bg_id.clone()]);
            s.reconcile_background_with_host(&agent, cx);
            assert!(s.background_running_ids().is_empty());
            s.clear_to_home(cx);
            assert_eq!(s.state().toasts().len(), 1);
        });
    });
}

#[gpui_kit::test]
fn complete_session_bind_syncs_saved_full_access_policy_into_host(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let agent = MinimalAgent::new_empty_isolated();
        let prefs = PreferencesStore::load_from(None);
        let sid = ThreadId::new();
        write_approval_policy(&prefs, Some(&sid.to_string()), ApprovalPolicy::FullAccess);
        cx.set_global(prefs);

        let store = cx.new(|_| AgentStore::new());
        store.update(cx, |s, cx| {
            s.complete_session_bind(
                sid.to_string(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
        });

        assert_eq!(
            agent.effective_pinned_approval_policy(Some(sid)),
            Some(ApprovalPolicy::FullAccess),
            "切回或绑定历史会话时，必须把已持久化的 FullAccess 策略同步固定到宿主机"
        );
    });
}

#[gpui_kit::test]
fn opening_new_dir_isolates_streaming_session_a_from_home_and_session_b(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let agent = MinimalAgent::new_empty_isolated();
        let store = cx.new(|_| AgentStore::new());
        let sid_a = ThreadId::new().to_string();

        store.update(cx, |s, cx| {
            s.complete_session_bind(
                sid_a.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            assert_eq!(
                s.window_binding(),
                WindowSessionBinding::Bound(sid_a.as_str())
            );

            // 会话 A 正常收到前半段流式输出。
            s.ingest_scoped_batch(
                &[
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_a.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::TurnStarted(TurnStartedEvent {
                                turn_id: TurnId::new(),
                                user_message_id: None,
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_a.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "会话 A 前半句".into(),
                            }),
                        ),
                    },
                ],
                false,
                &agent,
                cx,
            );
            assert_eq!(s.state().turns().len(), 1);

            // 模拟打开新目录 X → 进入干净新会话 / 首页视图 (`Unbound`)。
            s.clear_to_home(cx);
            assert_eq!(s.window_binding(), WindowSessionBinding::Unbound);
            assert!(s.state().turns().is_empty());

            // A 后续迟到的流式增量 & TurnComplete，加上一个占位非法流式增量与一个全球 MCP 事件同批到达。
            s.ingest_scoped_batch(
                &[
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_a.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "——绝不能污染新窗口".into(),
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_a.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::TurnComplete(TurnCompleteEvent {
                                turn_id: TurnId::new(),
                                usage: TokenUsage::default(),
                                status: TurnStatus::Success,
                                has_pending_continuation: false,
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: None,
                        event: Event::new(
                            "stray",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "无归属伪造流".into(),
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: None,
                        event: Event::new(
                            "",
                            EventMsg::McpServerStarted(McpServerStartedEvent {
                                server: "fs".into(),
                                tool_count: 1,
                                tool_names: vec![],
                                transport: McpTransportMirror::Stdio,
                            }),
                        ),
                    },
                ],
                false,
                &agent,
                cx,
            );

            // 验证窗口依然干净；全球 MCP 状态正常；A 已转入后台并收齐增量与终态。
            assert_eq!(s.state().loaded_session_id(), None);
            assert!(
                s.state().turns().is_empty(),
                "会话 A 的后续回复不得展示在打开新目录后的窗口中"
            );
            assert_eq!(s.state().mcp_servers().len(), 1);
            assert!(s.background_running_ids().is_empty());

            // 切回 A 时，后台保留的合并回合必须包含完整文本。
            s.complete_session_bind(
                sid_a.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            let combined = format!("{:?}", s.state().turns());
            assert!(combined.contains("会话 A 前半句——绝不能污染新窗口"));
        });
    });
}

#[gpui_kit::test]
fn async_switch_a_to_b_diverts_a_and_keeps_live_b(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let agent = MinimalAgent::new_empty_isolated();
        let store = cx.new(|_| AgentStore::new());
        let sid_a = ThreadId::new().to_string();
        let sid_b = ThreadId::new().to_string();

        store.update(cx, |s, cx| {
            s.complete_session_bind(
                sid_a.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );

            // 发起异步切换 A -> B：窗口锁定在 Binding(B)，阻断未绑定 PromptList 覆盖与 A 事件。
            s.begin_session_switch(&sid_b, cx);
            assert_eq!(
                s.window_binding(),
                WindowSessionBinding::Binding(sid_b.as_str())
            );

            s.ingest_scoped_batch(
                &[
                    ScopedSessionEvent {
                        session_id: None,
                        event: Event::new(
                            "",
                            EventMsg::PromptList(PromptListEvent {
                                available: vec![],
                                current_spec: "stale".into(),
                                active_layers: vec![],
                                selection: PromptSelection::Auto,
                                profile: "stale".into(),
                                fallback_reason: None,
                                groups: vec![],
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_a.as_str())),
                        event: Event::new(
                            "turn-only-a",
                            EventMsg::TurnStarted(TurnStartedEvent {
                                turn_id: TurnId::new(),
                                user_message_id: None,
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_b.as_str())),
                        event: Event::new(
                            "tb",
                            EventMsg::TurnStarted(TurnStartedEvent {
                                turn_id: TurnId::new(),
                                user_message_id: None,
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(std::sync::Arc::from(sid_b.as_str())),
                        event: Event::new(
                            "tb",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "来自 B 的实时增量".into(),
                            }),
                        ),
                    },
                ],
                false,
                &agent,
                cx,
            );

            assert!(s.state().turns().is_empty());
            assert!(s.state().prompt().is_none());

            s.complete_session_bind(
                sid_b.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            assert_eq!(
                s.window_binding(),
                WindowSessionBinding::Bound(sid_b.as_str())
            );
            let combined_b = format!("{:?}", s.state().turns());
            assert!(combined_b.contains("来自 B 的实时增量"));
            assert!(!combined_b.contains("turn-only-a"));
            assert_eq!(s.background_running_ids(), vec![sid_a]);
        });
    });
}
