//! 混合活动聚合折叠（多命令执行 + 推理思考二级默认折叠）无头 GPUI 集成测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};

use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::types::{ToolCallStatus, Turn, TurnItem, TurnRunStatus};
use crate::ui::conversation::activity::{ActivityEntry, ActivityStep, ActivityThinking};
use crate::ui::conversation::activity_summary::format_activity_summary;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在控件 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

fn setup(cx: &mut TestAppContext) -> VisualTestContext {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);
    vcx
}

fn tool_call_item(id: &str, name: &str, args: &str) -> TurnItem {
    TurnItem::ToolCall {
        tool_name: name.into(),
        args_summary: args.into(),
        call_id: id.into(),
        status: ToolCallStatus::Done,
        child_id: None,
        args_stream: None,
        output_stream: None,
    }
}

fn tool_out_item(id: &str, text: &str) -> TurnItem {
    TurnItem::ToolOutput {
        call_id: id.into(),
        text: text.into(),
        diff: None,
        path: None,
        is_error: false,
        child_id: None,
        elapsed_ms: Some(12),
    }
}

fn think_item(text: &str, started_at: u64, ended_at: u64) -> TurnItem {
    TurnItem::Thinking {
        text: text.into(),
        variant: zhuye_protocol::ThinkingDeltaKind::Summary,
        started_at: Some(started_at),
        ended_at: Some(ended_at),
    }
}

#[gpui_kit::test]
async fn multiple_commands_and_thinking_fold_into_one_outer_group_with_collapsed_children(
    cx: &mut TestAppContext,
) {
    let mut vcx = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-act-mix".into()));
            st.set_turns_for_test(vec![Turn {
                id: "turn-mix".into(),
                rollout_id: None,
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![
                    TurnItem::UserText {
                        text: "Research the three projects".into(),
                    },
                    TurnItem::AssistantText {
                        text: "I'll start by researching the three projects.".into(),
                        streaming: false,
                    },
                    tool_call_item("c1", "bash", "ls -la"),
                    tool_out_item("c1", "out-1"),
                    tool_call_item("c2", "bash", "pwd"),
                    tool_out_item("c2", "out-2"),
                    think_item("first reasoning trace", 100, 200),
                    tool_call_item("c3", "read", "README.md"),
                    tool_out_item("c3", "out-3"),
                    tool_call_item("c4", "read", "Cargo.toml"),
                    tool_out_item("c4", "out-4"),
                    think_item("second reasoning trace", 300, 500),
                    TurnItem::AssistantText {
                        text: "Research complete.".into(),
                        streaming: false,
                    },
                ],
            }]);
            cx.notify();
        });
    });
    settle(&mut vcx);

    // 1) 默认只保留一个大的可折叠区域
    assert!(vcx.debug_bounds("act-turn-mix:act:0").is_some());
    assert!(vcx.debug_bounds("act-turn-mix:act:1").is_none());
    assert!(vcx.debug_bounds("act-step-turn-mix:act:0:step:0").is_none());
    assert!(vcx.debug_bounds("think-turn-mix:act:0:think:6").is_none());

    // 2) 外层展开后，所有内部思考与命令条目仍默认保持折叠
    click(&mut vcx, "act-turn-mix:act:0");
    assert!(vcx.debug_bounds("act-step-turn-mix:act:0:step:0").is_some());
    assert!(vcx.debug_bounds("act-step-turn-mix:act:0:step:3").is_some());
    assert!(vcx.debug_bounds("think-turn-mix:act:0:think:6").is_some());
    assert!(vcx.debug_bounds("think-turn-mix:act:0:think:11").is_some());
    assert!(
        vcx.debug_bounds("act-step-body-turn-mix:act:0:step:0")
            .is_none()
            && vcx
                .debug_bounds("act-step-body-turn-mix:act:0:step:3")
                .is_none()
            && vcx
                .debug_bounds("think-body-turn-mix:act:0:think:6")
                .is_none()
            && vcx
                .debug_bounds("think-body-turn-mix:act:0:think:11")
                .is_none(),
        "外层展开后所有子内容仍应处于折叠状态"
    );

    // 3) 单独点开单条思考与单条命令，不影响其它同级折叠项
    click(&mut vcx, "think-turn-mix:act:0:think:6");
    assert!(
        vcx.debug_bounds("think-body-turn-mix:act:0:think:6")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("think-body-turn-mix:act:0:think:11")
            .is_none()
    );

    click(&mut vcx, "act-step-turn-mix:act:0:step:0");
    assert!(
        vcx.debug_bounds("act-step-body-turn-mix:act:0:step:0")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("act-step-body-turn-mix:act:0:step:3")
            .is_none()
    );

    // 4) 再次点击外层可整体收起
    click(&mut vcx, "act-turn-mix:act:0");
    assert!(vcx.debug_bounds("act-step-turn-mix:act:0:step:0").is_none());
    assert!(vcx.debug_bounds("think-turn-mix:act:0:think:6").is_none());
}

#[gpui_kit::test]
async fn running_activity_shows_current_work_and_session_lights_breathe(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    // 1) 验证外层摘要在命令执行中显示具体正在执行的工作、思考流式态显示正在思考
    vcx.read(|cx| {
        let entries = vec![
            ActivityEntry::Tool(ActivityStep {
                call_id: "c1".into(),
                tool_name: "read".into(),
                args_summary: "package.json".into(),
                status: ToolCallStatus::Done,
                output_text: None,
                diff: None,
                path: None,
                elapsed_ms: Some(4),
                is_error: false,
                child_id: None,
            }),
            ActivityEntry::Tool(ActivityStep {
                call_id: "c2".into(),
                tool_name: "bash".into(),
                args_summary: "node -e \"console.log(1)\"".into(),
                status: ToolCallStatus::Running,
                output_text: None,
                diff: None,
                path: None,
                elapsed_ms: None,
                is_error: false,
                child_id: None,
            }),
        ];
        let info = format_activity_summary(&entries, true, cx);
        assert!(info.running);
        assert_eq!(info.completed, 1);
        assert_eq!(info.total, 2);
        assert!(
            info.label.contains("node -e \"console.log(1)\""),
            "运行态外层摘要必须显示当前执行命令，避免误以为卡死: {}",
            info.label
        );

        let think_running = vec![ActivityEntry::Thinking(ActivityThinking {
            index: 0,
            text: String::new(),
            variant: zhuye_protocol::ThinkingDeltaKind::Raw,
            started_at: Some(10),
            ended_at: None,
        })];
        let th_info = format_activity_summary(&think_running, true, cx);
        assert!(th_info.running && th_info.label.contains("思考"));
    });

    // 2) 为侧栏注入会话并置为 Streaming 运行态，检查会话灯/顶栏灯/活动组灯呼吸特效
    let sidebar = vcx.read(|cx| shell.read(cx).sidebar.clone());
    for _ in 0..200 {
        if !vcx.read(|cx| sidebar.read(cx).loading) {
            break;
        }
        vcx.read(|cx| {
            cx.global::<crate::app::HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        settle(&mut vcx);
    }
    let sid = zhuye_protocol::ThreadId::new();
    let sid_str = sid.to_string();
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    vcx.update(|_, cx| {
        sidebar.update(cx, |sb, cx| {
            sb.refresh_seq = sb.refresh_seq.wrapping_add(1);
            sb.loading = false;
            sb.sessions = vec![zhuye_protocol::SessionInfo {
                session_id: sid,
                model: "stub/test".into(),
                started_at: chrono::Utc::now(),
                message_count: 1,
                title: Some("正在建站".into()),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_usd: None,
                workspace: None,
                parent_session_id: None,
            }];
            cx.notify();
        });
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some(sid_str.clone()));
            st.set_turns_for_test(vec![Turn {
                id: "turn-live".into(),
                rollout_id: None,
                status: TurnRunStatus::Streaming,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![TurnItem::ToolCall {
                    tool_name: "bash".into(),
                    args_summary: "npm run build".into(),
                    call_id: "c-live".into(),
                    status: ToolCallStatus::Running,
                    child_id: None,
                    args_stream: None,
                    output_stream: None,
                }],
            }]);
            cx.notify();
        });
    });
    settle(&mut vcx);

    let sb_pulse: &'static str =
        Box::leak(format!("sb-sess-dot-all-{sid_str}-pulse").into_boxed_str());
    assert!(
        vcx.debug_bounds(sb_pulse).is_some(),
        "侧栏正在运行会话前面的状态灯应激活呼吸特效: {sb_pulse}"
    );
    assert!(vcx.debug_bounds("chat-head-running-dot-pulse").is_some());
    assert!(vcx.debug_bounds("act-dot-turn-live:act:0-pulse").is_some());

    // 3) 回合完成后，呼吸特效立即收起
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let turns = s.state_mut_for_test().turns_mut_for_test();
            turns[0].status = TurnRunStatus::Done;
            if let TurnItem::ToolCall { status, .. } = &mut turns[0].items[0] {
                *status = ToolCallStatus::Done;
            }
            cx.notify();
        });
    });
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds(sb_pulse).is_none(),
        "会话结束运行后侧栏呼吸特效应停止"
    );
    assert!(vcx.debug_bounds("chat-head-running-dot-pulse").is_none());
    assert!(vcx.debug_bounds("act-dot-turn-live:act:0-pulse").is_none());
}

#[gpui_kit::test]
async fn turn_changes_card_renders_headerless_tool_diff_without_header_error(
    cx: &mut TestAppContext,
) {
    let mut vcx = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-diff-hl".into()));
            st.set_turns_for_test(vec![Turn {
                id: "turn-hl".into(),
                rollout_id: None,
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![
                    TurnItem::UserText {
                        text: "Edit main.rs".into(),
                    },
                    tool_call_item("e1", "edit", "src/main.rs"),
                    TurnItem::ToolOutput {
                        call_id: "e1".into(),
                        text: String::new(),
                        diff: Some(
                            "@@ -1,3 +1,3 @@\n fn main() {\n-    old();\n+    new();\n }\n".into(),
                        ),
                        path: Some("/tmp/demo/src/main.rs".into()),
                        is_error: false,
                        child_id: None,
                        elapsed_ms: Some(5),
                    },
                    TurnItem::AssistantText {
                        text: "已修改。".into(),
                        streaming: false,
                    },
                ],
            }]);
            cx.notify();
        });
    });
    settle(&mut vcx);

    click(&mut vcx, "changes-turn-hl");
    click(&mut vcx, "rev-diff-turn-hl-0");
    assert!(
        vcx.debug_bounds("zhuye-diff-viewer").is_some(),
        "点击本轮改动查看 Diff 后应正常渲染 DiffViewerView"
    );
    assert!(
        vcx.debug_bounds("zhuye-diff-error").is_none(),
        "无文件头工具 diff 不得显示解析错误"
    );
}

#[gpui_kit::test]
async fn workspace_changes_event_marks_presented_deliverable_in_turn_changes(
    cx: &mut TestAppContext,
) {
    use crate::ui::conversation::activity::derive_turn_changes_with_deliverables;
    use zhuye_protocol::event_msg::{
        WorkspaceChangeFile, WorkspaceChangeKind, WorkspaceChangesEvent,
    };
    use zhuye_protocol::{Event, EventMsg, TurnId};

    let mut vcx = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().agent.clone());

    let tid = TurnId::parse_str("00000000-0000-0000-0000-0000000000d1").unwrap();
    let tid_str = tid.to_string();
    let ev = WorkspaceChangesEvent {
        turn_id: tid,
        workspace: "/tmp/demo".into(),
        files: vec![WorkspaceChangeFile {
            path: "docs/report.md".into(),
            kind: WorkspaceChangeKind::Added,
            added_lines: 3,
            deleted_lines: 0,
            presented: true,
            diff_preview: Some("@@ -0,0 +1,2 @@\n+# Report\n+ok\n".into()),
        }],
        total_added: 3,
        total_deleted: 0,
        presented_files: vec!["docs/report.md".into()],
    };

    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new("wc-1", EventMsg::WorkspaceChanges(ev.clone()))],
                false,
                &agent,
                cx,
            );
            let st = s.state_mut_for_test();
            st.set_turns_for_test(vec![Turn {
                id: "turn-deliv".into(),
                rollout_id: Some(tid_str.clone()),
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![TurnItem::UserText {
                    text: "Generate report".into(),
                }],
            }]);
            cx.notify();
        });
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let st = store.read(cx).state();
        let wc = st
            .workspace_changes_for_turn("turn-deliv", Some(&tid_str))
            .expect("归约器应写入 WorkspaceChangesEvent");
        let turn = &st.turns()[0];
        let changes = derive_turn_changes_with_deliverables(turn, Some(wc));
        assert_eq!(changes.len(), 1);
        assert!(changes[0].presented, "应标记核心交付物 presented = true");
        assert_eq!(changes[0].added, 3);
    });

    click(&mut vcx, "changes-turn-deliv");
    assert!(
        vcx.debug_bounds("rev-diff-turn-deliv-0").is_some(),
        "展开交付物摘要卡后应出现 diff 按钮 rev-diff-turn-deliv-0"
    );
}

#[gpui_kit::test]
async fn running_turn_after_tool_done_shows_in_progress_indicator(cx: &mut TestAppContext) {
    let mut vcx = setup(cx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-post-tool".into()));
            st.set_turns_for_test(vec![Turn {
                id: "turn-post-tool".into(),
                rollout_id: None,
                status: TurnRunStatus::Streaming,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![
                    TurnItem::UserText {
                        text: "检查文件".into(),
                    },
                    tool_call_item("c1", "bash", "ls -la"),
                    tool_out_item("c1", "ok"),
                ],
            }]);
            cx.notify();
        });
    });
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("act-dot-turn-post-tool:act:0-pulse")
            .is_some(),
        "bash 工具完成但尚未收到助手回复时，运行中的回合仍须显示正在进行中呼吸灯"
    );
}
