//! 检查器「上下文窗口」卡片单元测试与无头 GPUI 交互回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::Event;
use zhuye_protocol::event_msg::{
    CompositionCategory, CompositionCategoryId, ContextCompositionEvent, EventMsg, TokenCountEvent,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::types::{
    AgentState, McpServerEntry, ServerRuntimeStatus, TokenPoint, TokenSnapshot, TokenState,
    ToolCallStatus, Turn, TurnItem, TurnRunStatus,
};
use crate::stores::{AgentStoreHandle, DockTabKind, InspectorTab};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::tests::boot_ui_harness;

use super::inspector_ctx_data::{
    CtxCountState, CtxHealth, CtxPartKind, WAFFLE_CELLS, fmt_k, headroom_requests, health_of,
    hit_pct_str,
};
use super::inspector_ctx_die_data::{CtxDieGranularity, build_die_scene};
use super::inspector_ctx_extract::build_context_window_data;
use super::inspector_ctx_layout::cells_of;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[test]
fn ctx_formatting_health_and_headroom_follow_contract() {
    assert_eq!(fmt_k(829), "829");
    assert_eq!(fmt_k(24_900), "24.9K");
    assert_eq!(fmt_k(975_000), "975K");
    assert_eq!(fmt_k(1_000_000), "1M");
    assert_eq!(fmt_k(1_520_000), "1.52M");

    assert_eq!(hit_pct_str(0, 0), "—");
    assert_eq!(hit_pct_str(0, 24_900), "0.00%");
    assert_eq!(hit_pct_str(1, 100_000), "0.01%");
    assert_eq!(hit_pct_str(99_999, 100_000), "99.99%");
    assert_eq!(hit_pct_str(20_000, 25_000), "80.00%");

    assert_eq!(health_of(0.02), CtxHealth::Ok);
    assert_eq!(health_of(0.74), CtxHealth::Ok);
    assert_eq!(health_of(0.75), CtxHealth::Warn);
    assert_eq!(health_of(0.89), CtxHealth::Warn);
    assert_eq!(health_of(0.90), CtxHealth::Bad);

    let series = vec![
        TokenPoint {
            seq: 1,
            input: 10_000,
            cached: 0,
            at: 1,
        },
        TokenPoint {
            seq: 2,
            input: 12_000,
            cached: 8_000,
            at: 2,
        },
        TokenPoint {
            seq: 3,
            input: 13_000,
            cached: 10_000,
            at: 3,
        },
        // 压缩回落点（< 0.6 * prev）应被忽略
        TokenPoint {
            seq: 4,
            input: 5_000,
            cached: 0,
            at: 4,
        },
        TokenPoint {
            seq: 5,
            input: 6_500,
            cached: 4_000,
            at: 5,
        },
    ];
    // steps = [2000, 1000, 1500] => median = 1500
    assert_eq!(headroom_requests(&series, 975_000), Some(650));
}

#[test]
fn extract_calibrates_categories_and_decomposes_turn_messages() {
    let mut state = AgentState::new();
    state.set_loaded_session_id_for_test(Some("1796127813564abcdef".into()));
    state.set_context_window_size_for_test(Some(1_000_000));
    state.push_mcp_server_for_test(McpServerEntry {
        name: "github".into(),
        status: ServerRuntimeStatus::Ready,
        tool_count: 6,
        tool_names: vec![],
        transport: None,
        error: None,
    });
    state.set_context_composition_for_test(Some(
        crate::stores::aux_types::ContextCompositionState {
            categories: vec![
                CompositionCategory {
                    id: CompositionCategoryId::SystemPrompt,
                    tokens: 3_100,
                },
                CompositionCategory {
                    id: CompositionCategoryId::ToolSchemas,
                    tokens: 4_300,
                },
                CompositionCategory {
                    id: CompositionCategoryId::McpTools,
                    tokens: 800,
                },
                CompositionCategory {
                    id: CompositionCategoryId::Memory,
                    tokens: 874,
                },
                CompositionCategory {
                    id: CompositionCategoryId::Messages,
                    tokens: 15_826,
                },
            ],
            updated_at: 1,
        },
    ));
    state.set_tokens_for_test(Some(TokenState {
        turn: TokenSnapshot {
            input: 24_900,
            output: 420,
            cached: 12_450,
            cache_write: 0,
            total: 25_320,
            cost_usd: None,
        },
        last_call_input: 24_900,
        last_provider: Some("anthropic".into()),
        last_model: Some("claude-sonnet-4".into()),
        history: vec![
            TokenPoint {
                seq: 1,
                input: 20_000,
                cached: 0,
                at: 1,
            },
            TokenPoint {
                seq: 2,
                input: 24_900,
                cached: 12_450,
                at: 2,
            },
        ],
        ..TokenState::default()
    }));
    state.push_turn_for_test(Turn {
        id: "t1".into(),
        rollout_id: None,
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
        items: vec![
            TurnItem::UserText {
                text: "inspect features doc".into(),
            },
            TurnItem::ToolCall {
                tool_name: "Bash".into(),
                args_summary: "cat /ZhuYe/docs/features.md".into(),
                call_id: "c1".into(),
                status: ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::ToolOutput {
                call_id: "c1".into(),
                text: "long documentation text ".repeat(200),
                diff: None,
                path: None,
                is_error: false,
                child_id: None,
                elapsed_ms: None,
            },
            TurnItem::ToolCall {
                tool_name: "Bash".into(),
                args_summary: "cargo test".into(),
                call_id: "c2".into(),
                status: ToolCallStatus::Done,
                child_id: None,
                args_stream: None,
                output_stream: None,
            },
            TurnItem::ToolOutput {
                call_id: "c2".into(),
                text: "test output ".repeat(300),
                diff: None,
                path: None,
                is_error: false,
                child_id: None,
                elapsed_ms: None,
            },
            TurnItem::AssistantText {
                text: "Done reading.".into(),
                streaming: false,
            },
        ],
    });

    let data = build_context_window_data(&state, Some(1_000_000), "").expect("ctx data");
    assert_eq!(data.count_state, CtxCountState::Counted);
    assert_eq!(data.used_tokens, 24_900);
    let total_sum: u32 = data.parts.iter().map(|p| p.tokens).sum();
    assert_eq!(u64::from(total_sum), 24_900);

    let files = data
        .parts
        .iter()
        .find(|p| p.kind == CtxPartKind::Files)
        .expect("files part");
    assert!(
        files
            .items
            .iter()
            .any(|it| it.name == "/ZhuYe/docs/features.md" && it.tag == "shell")
    );
    let results = data
        .parts
        .iter()
        .find(|p| p.kind == CtxPartKind::Results)
        .expect("results part");
    assert!(
        results
            .items
            .iter()
            .any(|it| it.name == "bash" && it.tag == "result")
    );
    let tools = data
        .parts
        .iter()
        .find(|p| p.kind == CtxPartKind::Tools)
        .expect("tools part");
    assert!(
        tools
            .items
            .iter()
            .any(|it| it.name == "github" && it.tag == "mcp" && it.count == 6)
    );

    // 3D 硅晶沙盘拓扑 & 400 格华夫矩阵校验
    let die_items = build_die_scene(&data, CtxDieGranularity::Items);
    assert!(!die_items.monoliths.is_empty() && die_items.monoliths.len() <= 9);
    let die_sum: u32 = die_items.monoliths.iter().map(|m| m.tokens).sum();
    assert_eq!(u64::from(die_sum), 24_900);
    let die_cached: u32 = die_items.monoliths.iter().map(|m| m.cached_tokens).sum();
    assert_eq!(die_cached, 12_450);

    let cells = cells_of(&data);
    assert_eq!(cells.len(), WAFFLE_CELLS);
    for part in &data.parts {
        assert!(
            cells.iter().any(|c| c.is_some_and(|x| x.kind == part.kind)),
            "类目 {:?} 至少应占 1 个华夫格",
            part.kind
        );
    }
}

#[gpui_kit::test]
async fn inspector_context_window_supports_map_grid_filter_and_fold(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
        ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-ctx-viz".into()));
            st.set_context_window_size_for_test(Some(1_000_000));
            st.push_turn_for_test(Turn {
                id: "t1".into(),
                rollout_id: None,
                status: TurnRunStatus::Done,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
                items: vec![
                    TurnItem::UserText {
                        text: "hello".into(),
                    },
                    TurnItem::ToolCall {
                        tool_name: "Read".into(),
                        args_summary: "/repo/README.md".into(),
                        call_id: "r1".into(),
                        status: ToolCallStatus::Done,
                        child_id: None,
                        args_stream: None,
                        output_stream: None,
                    },
                    TurnItem::ToolOutput {
                        call_id: "r1".into(),
                        text: "readme body ".repeat(120),
                        diff: None,
                        path: Some("/repo/README.md".into()),
                        is_error: false,
                        child_id: None,
                        elapsed_ms: None,
                    },
                ],
            });
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        "t1",
                        EventMsg::ContextComposition(ContextCompositionEvent {
                            categories: vec![
                                CompositionCategory {
                                    id: CompositionCategoryId::SystemPrompt,
                                    tokens: 3_100,
                                },
                                CompositionCategory {
                                    id: CompositionCategoryId::ToolSchemas,
                                    tokens: 5_100,
                                },
                                CompositionCategory {
                                    id: CompositionCategoryId::Memory,
                                    tokens: 874,
                                },
                                CompositionCategory {
                                    id: CompositionCategoryId::Messages,
                                    tokens: 15_826,
                                },
                            ],
                        }),
                    ),
                    Event::new(
                        "t1",
                        EventMsg::TokenCount(TokenCountEvent {
                            input_tokens: 20_000,
                            output_tokens: 300,
                            total_tokens: 20_300,
                            model: Some("claude-sonnet-4".into()),
                            provider: Some("anthropic".into()),
                            ..TokenCountEvent::default()
                        }),
                    ),
                    Event::new(
                        "t1",
                        EventMsg::TokenCount(TokenCountEvent {
                            input_tokens: 24_900,
                            output_tokens: 400,
                            cached_tokens: 12_000,
                            total_tokens: 25_300,
                            model: Some("claude-sonnet-4".into()),
                            provider: Some("anthropic".into()),
                            ..TokenCountEvent::default()
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("inspector-ctx-card").is_some());
    assert!(vcx.debug_bounds("inspector-ctx-ring").is_some());
    assert!(vcx.debug_bounds("inspector-ctx-remaining").is_some());
    assert!(
        vcx.debug_bounds("ctx-die-box").is_some(),
        "默认应渲染 3D 硅晶核心体块沙盘"
    );

    // 切换 3D 沙盘粒度（分类簇 <-> 明细柱）、展开间距与复位
    let cats_btn = vcx
        .debug_bounds("ctx-die-gran-cats")
        .expect("分类簇切换按钮应存在");
    vcx.simulate_click(cats_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("ctx-die-box").is_some());

    let explode_btn = vcx
        .debug_bounds("ctx-die-explode")
        .expect("展开间距按钮应存在");
    vcx.simulate_click(explode_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let reset_btn = vcx
        .debug_bounds("ctx-die-reset")
        .expect("视角复位按钮应存在");
    vcx.simulate_click(reset_btn.center(), Modifiers::default());
    settle(&mut vcx);

    // 切换至 400 格华夫矩阵
    let grid_btn = vcx
        .debug_bounds("ctx-look-grid")
        .expect("方格切换按钮应存在");
    vcx.simulate_click(grid_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("ctx-waffle-box").is_some(),
        "切换后应渲染 400 格方格矩阵"
    );
    assert!(vcx.debug_bounds("ctx-die-box").is_none());

    // 切回 3D 硅晶核心沙盘
    let die_btn = vcx
        .debug_bounds("ctx-look-die")
        .expect("3D 硅晶沙盘切换按钮应存在");
    vcx.simulate_click(die_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("ctx-die-box").is_some());

    // 折叠卡片再展开
    let fold_btn = vcx.debug_bounds("ctx-fold-btn").expect("折叠按钮应存在");
    vcx.simulate_click(fold_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("ctx-die-box").is_none(),
        "折叠后应仅保留紧凑头部"
    );

    let fold_btn = vcx
        .debug_bounds("ctx-fold-btn")
        .expect("折叠态按钮仍可点击");
    vcx.simulate_click(fold_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("ctx-die-box").is_some(),
        "再次点击应展开完整卡片"
    );
}

#[test]
fn inspector_uses_last_call_metrics_instead_of_cumulative_turn_totals() {
    let mut state = AgentState::new();
    state.set_tokens_for_test(Some(TokenState {
        // 模拟回合结束 `turn_total = true` 覆写 `turn` 为多轮累加和（100K/80K），
        // 而最近一次 LLM 请求本身是 25K 上下文、命中 22.5K（90%）。
        turn: TokenSnapshot {
            input: 100_000,
            output: 1_200,
            cached: 80_000,
            cache_write: 500,
            total: 101_200,
            cost_usd: None,
        },
        last_call_input: 25_000,
        last_call_cached: Some(22_500),
        last_call_cache_write: Some(0),
        last_provider: Some("openai".into()),
        last_model: Some("openai/MiniMax-M3.1-Flash".into()),
        ..TokenState::default()
    }));
    let data = build_context_window_data(&state, Some(1_000_000), "s-cache").expect("ctx data");
    assert_eq!(data.used_tokens, 25_000);
    assert_eq!(data.cache_read, 22_500);
    assert_eq!(data.cache_total, 25_000);
    assert!(data.has_cache_data);
}
