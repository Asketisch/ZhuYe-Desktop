//! 侧栏实时会话融合与生命周期刷新回归测试（对应会话 a07ff0af 0ms 空壳竞态与外源刷新修复）。

use gpui_kit::{TestAppContext, VisualTestContext, px};
use zhuye_protocol::event_msg::{
    AgentMessageDelta, TurnCompleteEvent, TurnStartedEvent, TurnStatus,
};
use zhuye_protocol::{Event, EventMsg, ThreadId, TokenUsage, TurnId};

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::{Turn, TurnItem, TurnRunStatus};
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn drain_initial_sidebar_refresh(
    vcx: &mut VisualTestContext,
    sidebar: &gpui_kit::Entity<crate::ui::harness::SidebarView>,
) {
    for _ in 0..200 {
        if !vcx.read(|cx| sidebar.read(cx).loading) {
            break;
        }
        vcx.read(|cx| {
            cx.global::<HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        draw_and_settle(vcx);
    }
}

#[gpui_kit::test]
async fn live_foreground_and_background_sessions_visible_before_disk_flush(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| NavController::go_home(cx));

    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    drain_initial_sidebar_refresh(&mut vcx, &sidebar_ent);

    // 清空磁盘快照以模拟 t=0ms 落盘竞态（磁盘尚无 JSONL 或仅有 SessionMeta 空壳）。
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.refresh_seq = sb.refresh_seq.wrapping_add(1);
            sb.loading = false;
            sb.sessions.clear();
            cx.notify();
        });
    });

    let fg_sid = ThreadId::new();
    let fg_sid_str = fg_sid.to_string();
    let bg_sid = ThreadId::new();
    let bg_sid_str = bg_sid.to_string();

    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| {
            let st = store.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some(fg_sid_str.clone()));
            st.push_turn_for_test(Turn {
                id: "sub-fg-1".into(),
                rollout_id: Some(TurnId::new().to_string()),
                items: vec![TurnItem::UserText {
                    text: "更新 submodule 到最新 main 分支".into(),
                }],
                status: TurnRunStatus::Streaming,
                tokens: None,
                duration_ms: None,
                completed_at: None,
                complete_status: None,
            });
            cx.notify();
        });
        // 同时让另一会话进入后台托管活跃态（未在磁盘列表出现）。
        store_h.update(cx, |store, cx| {
            store.ingest_background_event(
                &bg_sid_str,
                &Event::new(
                    "bg-sub-1",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id: TurnId::new(),
                        user_message_id: None,
                    }),
                ),
                cx,
            );
        });
    });
    draw_and_settle(&mut vcx);

    let fg_sel: &'static str = Box::leak(format!("sb-sess-{fg_sid_str}").into_boxed_str());
    let bg_sel: &'static str = Box::leak(format!("sb-sess-{bg_sid_str}").into_boxed_str());
    assert!(
        vcx.debug_bounds(fg_sel).is_some(),
        "磁盘未就绪时，当前活跃前台会话必须立即显示在侧栏「会话」列表中"
    );
    assert!(
        vcx.debug_bounds(bg_sel).is_some(),
        "磁盘未就绪时，活跃后台托管会话也必须立即显示在侧栏「会话」列表中"
    );

    vcx.read(|cx| {
        let merged = sidebar_ent.read(cx).collect_merged_sessions(None, cx);
        let fg = merged
            .iter()
            .find(|s| s.session_id == fg_sid)
            .expect("合并列表应含前台会话");
        assert_eq!(fg.title.as_deref(), Some("更新 submodule 到最新 main 分支"));
    });
}

#[gpui_kit::test]
async fn lifecycle_events_refresh_session_list_once_on_output_and_on_completion(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    drain_initial_sidebar_refresh(&mut vcx, &sidebar_ent);

    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    let nav = vcx.update(|_, cx| NavController::entity(cx));

    let base_seq = vcx.read(|cx| nav.read(cx).session_reload_seq);
    let turn_id = TurnId::new();

    // 1. 仅 TurnStarted 不抢跑刷盘（TurnStarted 早于 turn_runner 首条消息写盘）。
    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| {
            store.ingest_foreground_batch(
                &[Event::new(
                    "s1",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id,
                        user_message_id: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    assert_eq!(vcx.read(|cx| nav.read(cx).session_reload_seq), base_seq);

    // 2. 首个流式 delta 触发恰好一次刷新；后续 delta 不重复触发。
    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| {
            store.ingest_foreground_batch(
                &[Event::new(
                    "s1",
                    EventMsg::AgentMessageDelta(AgentMessageDelta {
                        delta: "hello".into(),
                    }),
                )],
                false,
                &agent,
                cx,
            );
            store.ingest_foreground_batch(
                &[Event::new(
                    "s1",
                    EventMsg::AgentMessageDelta(AgentMessageDelta {
                        delta: " world".into(),
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    assert_eq!(vcx.read(|cx| nav.read(cx).session_reload_seq), base_seq + 1);

    // 3. TurnComplete 再次触发一次刷新，更新消息数与派生标题。
    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| {
            store.ingest_foreground_batch(
                &[Event::new(
                    "s1",
                    EventMsg::TurnComplete(TurnCompleteEvent {
                        turn_id,
                        usage: TokenUsage::default(),
                        status: TurnStatus::Success,
                        has_pending_continuation: false,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    assert_eq!(vcx.read(|cx| nav.read(cx).session_reload_seq), base_seq + 2);

    // 4. 后台会话首次产出与终态同样触发刷新，但中间 delta 不重复触发。
    let bg_sid = ThreadId::new().to_string();
    let bg_turn = TurnId::new();
    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| {
            store.ingest_background_event(
                &bg_sid,
                &Event::new(
                    "bg1",
                    EventMsg::TurnStarted(TurnStartedEvent {
                        turn_id: bg_turn,
                        user_message_id: None,
                    }),
                ),
                cx,
            );
            store.ingest_background_event(
                &bg_sid,
                &Event::new(
                    "bg1",
                    EventMsg::AgentMessageDelta(AgentMessageDelta {
                        delta: "chunk1".into(),
                    }),
                ),
                cx,
            );
            store.ingest_background_event(
                &bg_sid,
                &Event::new(
                    "bg1",
                    EventMsg::AgentMessageDelta(AgentMessageDelta {
                        delta: "chunk2".into(),
                    }),
                ),
                cx,
            );
            store.ingest_background_event(
                &bg_sid,
                &Event::new(
                    "bg1",
                    EventMsg::TurnComplete(TurnCompleteEvent {
                        turn_id: bg_turn,
                        usage: TokenUsage::default(),
                        status: TurnStatus::Success,
                        has_pending_continuation: false,
                    }),
                ),
                cx,
            );
        });
    });
    assert_eq!(vcx.read(|cx| nav.read(cx).session_reload_seq), base_seq + 4);

    // 切回开屏主页后仅渲染纯英雄区，不挂载任何最近历史会话卡片。
    vcx.update(|_, cx| {
        let store_h = cx.global::<AgentStoreHandle>().0.clone();
        store_h.update(cx, |store, cx| store.clear_to_home(cx));
    });
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds("zhuye-home-hero").is_some(),
        "开屏主页应渲染纯英雄区"
    );
    assert!(
        vcx.debug_bounds("hero-rec-0").is_none(),
        "开屏主页不应挂载最近历史会话卡片"
    );
}
