//! Wave 1 核心聊天工作台外壳无头 GPUI 集成测试。

use gpui_kit::{AppContext as _, Entity, TestAppContext};
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::PlanReadyEvent;
use zhuye_protocol::{Event, EventMsg, PlanId, RiskLevel, ThinkingDeltaKind};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::{PendingApproval, PendingApprovalKind, PendingPlan, PendingPlanKind};
use crate::stores::{
    AgentStore, AgentStoreHandle, PreferencesStore, ShellUiHandle, ShellUiStore, Turn, TurnItem,
    TurnRunStatus,
};
use crate::theme::{ThemePreference, ThemeState, UiPrefs};
use crate::ui::HarnessAppShell;
use crate::ui::conversation::activity::{
    ActivityEntry, GroupedTurnBlock, count_diff_lines, derive_turn_changes, edit_rewind_target_for,
    group_turn_items,
};
use crate::ui::fuzzy::fuzzy_score;
use crate::ui::harness::sidebar_row::SUB_SESSION_FOLD_LIMIT;
use crate::ui::input::slash::{SlashOutcome, execute_slash_command};
use crate::ui::input::slash_popup::filter_slash_suggestions;
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::primitives::theme;

/// 串行化会改写进程级 `ZHUYE_REMOTE_*` 环境变量的无头远程 UI 集成测试，避免并发测试相互覆盖环境变量。
#[cfg(feature = "test-support")]
pub(crate) static REMOTE_TEST_ENV_SEM: tokio::sync::Semaphore =
    tokio::sync::Semaphore::const_new(1);

pub(crate) fn boot_ui_harness(cx: &mut TestAppContext) -> Entity<HarnessAppShell> {
    static REMOTE_SIDECAR_TEST_INIT: std::sync::Once = std::sync::Once::new();
    REMOTE_SIDECAR_TEST_INIT.call_once(|| {
        zhuye_desktop_host::remote_ext::register_inprocess_test_spawner(|addr, token| {
            Box::pin(async move {
                zhuye_remote_host::ipc_client::run_sidecar_client(&addr, &token).await
            })
        });
    });
    let _ = MinimalAgent::ensure_isolated_zhuye_home_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(PreferencesStore::load_from(None));
        cx.set_global(I18nState { locale: Locale::En });
        ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
        let agent_store = cx.new(|_| AgentStore::new());
        let shell_ui = cx.new(|_| ShellUiStore::from_persisted(&Default::default()));
        cx.set_global(AgentStoreHandle(agent_store));
        cx.set_global(ShellUiHandle(shell_ui));
        // 用隔离配置启动宿主:绝不读写真实用户 ~/.zhuye(预设 id 去重等断言
        // 会被机器上的真实模型组污染,测试持久化也不得落盘到用户目录)。
        HostRuntime::boot_for_test(MinimalAgent::new_empty_isolated(), cx)
            .expect("host boot for test");
        ShellActions::sync_active_plugins(cx);
        crate::app::wire_menu_commands(cx);
    });
    let mut shell_out = None;
    let (_root, _vcx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| HarnessAppShell::new(window, cx));
        shell_out = Some(shell.clone());
        gpui_kit::base::Root::new(shell, window, cx)
    });
    shell_out.expect("HarnessAppShell initialized")
}

/// 全栈用例入口：与 [`boot_ui_harness`] 相同界面装配，但宿主走带生产事件泵的测试启动。
pub(crate) fn boot_ui_harness_with_pump(cx: &mut TestAppContext) -> Entity<HarnessAppShell> {
    crate::ui::fullstack::boot_ui_harness_with_pump(cx)
}

#[test]
fn activity_grouping_and_turn_changes_match_wave1_rules() {
    let turn = Turn {
        id: "turn-1".to_string(),
        rollout_id: None,
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
        items: vec![
            TurnItem::UserText {
                text: "Fix src/main.rs".to_string(),
            },
            TurnItem::Thinking {
                text: "Inspecting".to_string(),
                variant: ThinkingDeltaKind::Raw,
                started_at: Some(100),
                ended_at: Some(350),
            },
            TurnItem::ToolCall {
                tool_name: "read".to_string(),
                args_summary: "src/main.rs".to_string(),
                call_id: "c1".to_string(),
                status: crate::stores::types::ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::ToolCall {
                tool_name: "edit".to_string(),
                args_summary: "src/main.rs".to_string(),
                call_id: "c2".to_string(),
                status: crate::stores::types::ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::ToolOutput {
                call_id: "c2".to_string(),
                text: "ok".to_string(),
                diff: Some(
                    "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-old\n+new\n".to_string(),
                ),
                path: Some("src/main.rs".to_string()),
                is_error: false,
                child_id: None,
                elapsed_ms: Some(12),
            },
            TurnItem::AssistantText {
                text: "Updated.".to_string(),
                streaming: false,
            },
        ],
    };

    let grouped = group_turn_items(&turn);
    assert_eq!(grouped.len(), 3);
    assert!(matches!(grouped[0], GroupedTurnBlock::UserText { .. }));
    assert!(matches!(
        &grouped[1],
        GroupedTurnBlock::ActivityGroup { entries, .. }
            if entries.len() == 3
                && matches!(entries[0], ActivityEntry::Thinking(_))
                && matches!(entries[1], ActivityEntry::Tool(_))
                && matches!(entries[2], ActivityEntry::Tool(_))
    ));
    assert!(matches!(
        grouped[2],
        GroupedTurnBlock::AssistantMarkdown { .. }
    ));

    // 仅单一思考块（无相邻工具）保持独立折叠；多轮交替“工具 <-> 思考”合并为一个活动组。
    let single_think_turn = Turn {
        id: "turn-single-think".to_string(),
        rollout_id: None,
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
        items: vec![
            TurnItem::UserText {
                text: "hi".to_string(),
            },
            TurnItem::Thinking {
                text: "only think".to_string(),
                variant: ThinkingDeltaKind::Summary,
                started_at: Some(10),
                ended_at: Some(20),
            },
            TurnItem::AssistantText {
                text: "hello".to_string(),
                streaming: false,
            },
        ],
    };
    let single_grouped = group_turn_items(&single_think_turn);
    assert!(matches!(
        single_grouped[1],
        GroupedTurnBlock::Thinking { .. }
    ));

    let multi_turn = Turn {
        id: "turn-chain".to_string(),
        rollout_id: None,
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
        items: vec![
            TurnItem::AssistantText {
                text: "I'll start.".to_string(),
                streaming: false,
            },
            TurnItem::ToolCall {
                tool_name: "bash".to_string(),
                args_summary: "pwd".to_string(),
                call_id: "b1".to_string(),
                status: crate::stores::types::ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::Thinking {
                text: "t1".to_string(),
                variant: ThinkingDeltaKind::Summary,
                started_at: Some(0),
                ended_at: Some(100),
            },
            TurnItem::AssistantText {
                text: "   ".to_string(),
                streaming: false,
            },
            TurnItem::ToolCall {
                tool_name: "read".to_string(),
                args_summary: "Cargo.toml".to_string(),
                call_id: "r1".to_string(),
                status: crate::stores::types::ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::Thinking {
                text: "t2".to_string(),
                variant: ThinkingDeltaKind::Summary,
                started_at: Some(100),
                ended_at: Some(300),
            },
            TurnItem::AssistantText {
                text: "Done.".to_string(),
                streaming: false,
            },
        ],
    };
    let chain = group_turn_items(&multi_turn);
    assert_eq!(chain.len(), 3, "全部交替思考与工具段应折叠进同一个活动组");
    assert!(matches!(
        &chain[1],
        GroupedTurnBlock::ActivityGroup { entries, .. } if entries.len() == 4
    ));

    let changes = derive_turn_changes(&turn);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].added, 1);
    assert_eq!(changes[0].removed, 1);
    assert_eq!(count_diff_lines(&changes[0].diff), (1, 1));
    assert_eq!(
        edit_rewind_target_for(&[turn], "turn-1"),
        Some(("turn-1".to_string(), "Fix src/main.rs".to_string()))
    );
}

#[test]
fn fuzzy_and_slash_filter_rank_exact_matches_first() {
    assert!(fuzzy_score("set", "Settings").expect("match") > 0);
    assert!(fuzzy_score("cfg", "config.toml").expect("subseq") > 0);
    assert!(fuzzy_score("zzzz", "Settings").is_none());

    let compact = filter_slash_suggestions("comp", &[]);
    assert!(!compact.is_empty());
    assert_eq!(compact[0].name, "compact");
    assert_eq!(SUB_SESSION_FOLD_LIMIT, 3);
}

#[gpui_kit::test]
async fn shell_toggles_and_navigation_work_cleanly(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);

    cx.update(|cx| {
        assert!(!theme(cx).bg.is_transparent());
        ShellActions::toggle_rail(cx);
        assert!(!cx.global::<ShellUiHandle>().0.read(cx).rail_open);

        ShellActions::toggle_dock(cx);
        assert!(cx.global::<ShellUiHandle>().0.read(cx).dock_open);

        ShellActions::toggle_palette(Some(true), cx);
        assert!(cx.global::<ShellUiHandle>().0.read(cx).palette_open);

        ShellActions::toggle_palette(Some(false), cx);
        assert!(!cx.global::<ShellUiHandle>().0.read(cx).palette_open);

        NavController::navigate(NavRoute::Settings, cx);
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Settings);

        assert_eq!(execute_slash_command("/clear", cx), SlashOutcome::Handled);
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Home);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn composer_prefill_and_takeovers_state_transitions(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];

    let _ = cx.update_window(win, |_, window, cx| {
        let chat = shell.read(cx).chat.clone();
        let composer = chat.read(cx).composer.clone();
        composer.update(cx, |comp, cx| {
            comp.prefill("Summarize this codebase".to_string(), None, window, cx);
            assert_eq!(
                comp.textarea.read(cx).value().as_ref(),
                "Summarize this codebase"
            );
        });

        let agent_h = cx.global::<AgentStoreHandle>().0.clone();
        agent_h.update(cx, |store, cx| {
            let st = store.state_mut_for_test();
            st.push_pending_approval_for_test(PendingApproval {
                id: "req-1".to_string(),
                kind: PendingApprovalKind::Tool,
                title: "bash".to_string(),
                preview: "cargo check".to_string(),
                args: None,
                risk: RiskLevel::Low,
                source_role: None,
                source_session_id: None,
            });
            st.set_pending_plan_for_test(Some(PendingPlan {
                id: "plan-1".to_string(),
                kind: PendingPlanKind::Ready,
                content: "# Ready".to_string(),
                path: None,
            }));
            cx.notify();
        });
    });
    cx.run_until_parked();

    cx.update(|cx| {
        let state = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(state.pending_approvals().len(), 1);
        assert!(state.pending_plan().is_some());

        // 通过事件投影验证 PlanReady 更新，与 UI 一致的收敛语义。
        let ev = Event {
            id: "e1".into(),
            msg: EventMsg::PlanReady(PlanReadyEvent {
                plan_id: PlanId::new(),
                markdown: "step 1".into(),
                path: None,
            }),
            seq: 1,
        };
        let agent_h = cx.global::<AgentStoreHandle>().0.clone();
        let agent = cx.global::<HostRuntime>().agent.clone();
        agent_h.update(cx, |store, cx| {
            store.ingest_foreground_batch(&[ev], false, &agent, cx);
        });
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .pending_plan()
                .is_some()
        );
    });
}

#[test]
fn subagent_tool_items_group_into_activity_steps() {
    use crate::stores::types::{ToolCallStatus, Turn, TurnItem, TurnRunStatus};
    use crate::ui::conversation::activity::ActivityEntry;

    let turn = Turn {
        id: "turn-sub".to_string(),
        rollout_id: None,
        status: TurnRunStatus::Streaming,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
        items: vec![
            TurnItem::ToolCall {
                tool_name: "call_explorer".to_string(),
                args_summary: "inspect".to_string(),
                call_id: "c-parent".to_string(),
                status: ToolCallStatus::Running,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::SubagentTool {
                child_id: "fad6bcf0-1234".to_string(),
                role: "explorer".to_string(),
                tool_name: "bash".to_string(),
                call_id: Some("c-sub-1".to_string()),
                done: true,
                is_error: false,
            },
            TurnItem::SubagentTool {
                child_id: "fad6bcf0-1234".to_string(),
                role: "explorer".to_string(),
                tool_name: "glob".to_string(),
                call_id: Some("c-sub-2".to_string()),
                done: false,
                is_error: false,
            },
        ],
    };

    let grouped = group_turn_items(&turn);
    assert_eq!(grouped.len(), 1, "主 Agent 工具调用应独立成组");
    let GroupedTurnBlock::ActivityGroup { entries, .. } = &grouped[0] else {
        panic!("预期 ActivityGroup");
    };
    assert_eq!(
        entries.len(),
        1,
        "历史残留的 SubagentTool 不得混入主 Agent 活动组"
    );
    match &entries[0] {
        ActivityEntry::Tool(step) => {
            assert_eq!(step.tool_name, "call_explorer");
            assert_eq!(step.status, ToolCallStatus::Running);
        }
        other => panic!("unexpected: {other:?}"),
    }

    // 验证实时 SubagentProgress 仅写入 subagents.feed 且 ToolBegin/ToolEnd 原地配对，不污染主 turns。
    use crate::stores::AgentState;
    use crate::stores::reducer::reduce_event;
    use zhuye_protocol::TurnId;
    use zhuye_protocol::event_msg::{
        SubagentProgressEvent, SubagentProgressKind, TurnStartedEvent,
    };
    let mut state = AgentState::default();
    let base_ev = |msg| Event {
        id: "t-parent".to_string(),
        msg,
        seq: 1,
    };
    reduce_event(
        &mut state,
        &base_ev(EventMsg::TurnStarted(TurnStartedEvent {
            turn_id: TurnId::new(),
            user_message_id: None,
        })),
    );
    reduce_event(
        &mut state,
        &base_ev(EventMsg::SubagentProgress(SubagentProgressEvent {
            child_id: "ffd2f461-child".to_string(),
            role: "explorer".to_string(),
            kind: SubagentProgressKind::Message,
            text: "inspecting workspace".to_string(),
            call_id: None,
        })),
    );
    reduce_event(
        &mut state,
        &base_ev(EventMsg::SubagentProgress(SubagentProgressEvent {
            child_id: "ffd2f461-child".to_string(),
            role: "explorer".to_string(),
            kind: SubagentProgressKind::ToolBegin,
            text: "bash".to_string(),
            call_id: Some("c-sub-1".to_string()),
        })),
    );
    reduce_event(
        &mut state,
        &base_ev(EventMsg::SubagentProgress(SubagentProgressEvent {
            child_id: "ffd2f461-child".to_string(),
            role: "explorer".to_string(),
            kind: SubagentProgressKind::ToolEnd,
            text: "bash (failed)".to_string(),
            call_id: Some("c-sub-1".to_string()),
        })),
    );
    let has_leaked_sub_item = state.turns().iter().any(|t| {
        t.items.iter().any(|it| {
            matches!(
                it,
                TurnItem::SubagentMessage { .. } | TurnItem::SubagentTool { .. }
            )
        })
    });
    assert!(
        !has_leaked_sub_item,
        "SubagentProgress 严禁写入主 Agent turns"
    );
    let feed = &state.subagents().feed;
    assert_eq!(
        feed.len(),
        2,
        "ToolBegin/ToolEnd 应在 subagents.feed 原地配对"
    );
    assert_eq!(feed[0].kind, Some(SubagentProgressKind::Message));
    assert_eq!(feed[0].text, "inspecting workspace");
    assert_eq!(feed[1].kind, Some(SubagentProgressKind::ToolEnd));
    assert!(feed[1].done);
    assert!(feed[1].is_error);
    assert_eq!(feed[1].text, "bash (failed)");
    assert_eq!(state.subagents().progress_seq, 3);
}

#[gpui_kit::test]
async fn subagent_approval_source_and_dock_button_open_capsule(cx: &mut TestAppContext) {
    use zhuye_protocol::event_msg::{
        ApprovalKind, ApprovalRequestEvent, SubagentRunStateMirror, SubagentStatusEvent,
        SubagentStatusSnapshot,
    };

    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];

    cx.update(|cx| {
        let agent_h = cx.global::<AgentStoreHandle>().0.clone();
        let agent = cx.global::<HostRuntime>().agent.clone();
        agent_h.update(cx, |store, cx| {
            store.ingest_foreground_batch(
                &[
                    Event::new(
                        "s1",
                        EventMsg::ApprovalRequest(ApprovalRequestEvent {
                            request_id: "sub-ap-1".into(),
                            kind: ApprovalKind::Tool {
                                tool_name: "bash".into(),
                                args: serde_json::json!({"cmd": "echo hi"}),
                            },
                            risk: RiskLevel::Medium,
                            source_role: Some("explorer".into()),
                            source_session_id: Some("fad6bcf0-aabb-ccdd".into()),
                        }),
                    ),
                    Event::new(
                        "s1",
                        EventMsg::SubagentStatus(SubagentStatusEvent {
                            children: vec![SubagentStatusSnapshot {
                                child_id: "fad6bcf0-aabb-ccdd".into(),
                                role: "explorer".into(),
                                state: SubagentRunStateMirror::Running,
                                started_at: chrono::Utc::now(),
                                finished_at: None,
                                iteration: 1,
                                current_tool: Some("bash".into()),
                                total_tokens: 100,
                                last_event: Some("bash".into()),
                            }],
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
        });
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(st.pending_approvals().len(), 1);
        assert_eq!(
            st.pending_approvals()[0].source_role.as_deref(),
            Some("explorer")
        );
        assert_eq!(
            st.pending_approvals()[0].source_session_id.as_deref(),
            Some("fad6bcf0-aabb-ccdd")
        );
    });
    cx.run_until_parked();

    let _ = cx.update_window(win, |_, window, cx| {
        let chat = shell.read(cx).chat.clone();
        chat.update(cx, |this, cx| {
            this.capsule_sections.subagents_open = true;
            crate::ui::harness::todo_capsule::apply_capsule_open(this, true, cx);
            this.focus_handle.focus(window, cx);
        });
        let chat_r = chat.read(cx);
        assert!(chat_r.todo_pop_open);
        assert!(chat_r.capsule_sections.subagents_open);
    });
    cx.run_until_parked();
}
