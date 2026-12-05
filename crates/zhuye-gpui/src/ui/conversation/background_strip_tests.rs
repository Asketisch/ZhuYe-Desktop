//! 后台进程状态条与侧栏活跃标记在 GPUI 渲染层中的行为测试。

use gpui_kit::{Modifiers, VisualTestContext, px};
use zhuye_protocol::event_msg::{BackgroundTaskEvent, BackgroundTaskStatusMirror, EventMsg};
use zhuye_protocol::{Event, SessionInfo, ThreadId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn background_strip_renders_collapses_and_dismisses_finished(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    let events = vec![
        Event::new(
            "e-run",
            EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
                task_id: "bg-1".into(),
                kind: "bash".into(),
                command: "cargo test --workspace".into(),
                status: BackgroundTaskStatusMirror::Running,
                exit_code: None,
                elapsed_ms: 2_300,
                output_preview: Some("Compiling zhuye-core...".into()),
                auto_wake: true,
            }),
        ),
        Event::new(
            "e-done",
            EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
                task_id: "bg-2".into(),
                kind: "bash".into(),
                command: "echo ok".into(),
                status: BackgroundTaskStatusMirror::Completed,
                exit_code: Some(0),
                elapsed_ms: 120,
                output_preview: Some("ok".into()),
                auto_wake: true,
            }),
        ),
    ];
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.state_mut_for_test()
                .set_loaded_session_id_for_test(Some("sess-bg-1".into()));
            s.ingest_foreground_batch(&events, false, &agent, cx);
        });
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("bg-tasks-strip").is_some());
    assert!(vcx.debug_bounds("bg-task-row-bg-1").is_some());
    assert!(vcx.debug_bounds("bg-kill-bg-1").is_some());
    assert!(vcx.debug_bounds("bg-task-row-bg-2").is_some());
    assert!(vcx.debug_bounds("bg-dismiss-bg-2").is_some());
    assert!(vcx.debug_bounds("bg-strip-clear").is_some());

    // 点击收起：行元素隐藏，条头与切换按钮保留
    let toggle_bounds = vcx
        .debug_bounds("bg-strip-toggle")
        .expect("bg-strip-toggle bounds");
    vcx.simulate_click(toggle_bounds.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("bg-tasks-strip").is_some());
    assert!(vcx.debug_bounds("bg-task-row-bg-1").is_none());

    // 再次展开并清除已完成项
    let toggle_bounds = vcx
        .debug_bounds("bg-strip-toggle")
        .expect("bg-strip-toggle bounds");
    vcx.simulate_click(toggle_bounds.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("bg-task-row-bg-1").is_some());

    let dismiss_bounds = vcx
        .debug_bounds("bg-dismiss-bg-2")
        .expect("bg-dismiss-bg-2 bounds");
    vcx.simulate_click(dismiss_bounds.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("bg-task-row-bg-2").is_none());
    assert!(vcx.debug_bounds("bg-task-row-bg-1").is_some());
}

#[gpui_kit::test]
async fn sidebar_shows_running_indicator_for_background_process_session(
    cx: &mut gpui_kit::TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    for _ in 0..200 {
        if !vcx.read(|cx| sidebar_ent.read(cx).loading) {
            break;
        }
        vcx.read(|cx| {
            cx.global::<HostRuntime>().tokio.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        settle(&mut vcx);
    }

    let tid = ThreadId::new();
    let tid_str = tid.to_string();
    let sess = SessionInfo {
        session_id: tid,
        model: "m1".into(),
        started_at: chrono::Utc::now(),
        message_count: 1,
        title: Some("编译监听会话".into()),
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_usd: None,
        workspace: Some("/tmp/ws-bg".into()),
        parent_session_id: None,
    };

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    let ev = [Event::new(
        "e-bg",
        EventMsg::BackgroundTaskUpdated(BackgroundTaskEvent {
            task_id: "bg-dot-1".into(),
            kind: "bash".into(),
            command: "sleep 10".into(),
            status: BackgroundTaskStatusMirror::Running,
            exit_code: None,
            elapsed_ms: 400,
            output_preview: None,
            auto_wake: true,
        }),
    )];
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.loading = false;
            sb.sessions = vec![sess];
            cx.notify();
        });
        store.update(cx, |s, cx| {
            s.state_mut_for_test()
                .set_loaded_session_id_for_test(Some(tid_str.clone()));
            s.ingest_foreground_batch(&ev, false, &agent, cx);
        });
    });
    settle(&mut vcx);

    // 即使当前没有 Streaming Turn，有活跃后台进程时侧栏运行呼吸灯仍应点亮。
    let running_all = vcx.read(|cx| {
        sidebar_ent
            .read(cx)
            .collect_sidebar_groups("", &Default::default(), cx)
            .running_ids
    });
    assert!(running_all.contains(&tid_str));
    let pulse_sel: &'static str =
        Box::leak(format!("sb-sess-dot-all-{tid_str}-pulse").into_boxed_str());
    assert!(vcx.debug_bounds(pulse_sel).is_some());
}
