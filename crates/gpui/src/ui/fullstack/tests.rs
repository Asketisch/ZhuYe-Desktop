//! 全栈夹具自测：假模型分块、带泵投递、绑定与插件刷新、等待超时诊断。

#[gpui_kit::test]
async fn binding_and_plugin_refresh_return_to_ui(cx: &mut TestAppContext) {
    use crate::stores::plugin_ui::PluginUiStore;
    use zhuye_desktop_host::services::{desktop_plugins, sessions};

    let (_shell, mut vcx, mut h) = boot_fullstack(cx);
    let sid = sessions::create_session();
    vcx.update(|_, cx| crate::ui::nav::NavController::open_session(&sid, cx));
    h.wait_bound(&mut vcx, Some(&sid));
    let store = vcx.read(|cx| PluginUiStore::handle(cx).unwrap());
    let revision = vcx.read(|cx| store.read(cx).rev);
    let ui = std::thread::current().id();
    let agent = h.host.agent.clone();
    let worker = h.host.block_on(async move {
        tokio::task::spawn_blocking(move || {
            desktop_plugins::refresh_desktop_plugins(&agent);
            std::thread::current().id()
        })
        .await
        .expect("插件刷新线程")
    });
    assert_ne!(worker, ui);
    assert_eq!(vcx.read(|cx| store.read(cx).rev), revision);
    wait_until(&mut vcx, &mut h.events, Some(&h.model), |vcx| {
        vcx.read(|cx| store.read(cx).rev > revision)
    });
    assert_eq!(std::thread::current().id(), ui);
    assert!(h.model.recorded_requests().is_empty());
}

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use gpui_kit::TestAppContext;
use zhuye_protocol::event_msg::GuardStatsEvent;
use zhuye_protocol::{Event, EventMsg};

use super::fake_model::{FakeModelReply, FakeOpenAiModel};
use super::{boot_fullstack, wait_until, wait_until_rounds};
use crate::stores::AgentStoreHandle;
use crate::stores::{TurnItem, TurnRunStatus};
use crate::ui::HarnessAppShell;
use crate::ui::tests::{boot_ui_harness, boot_ui_harness_with_pump};
use gpui_kit::{Entity, Modifiers, VisualTestContext, px};

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let b = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("缺少可见控件 {selector}"));
    assert!(
        b.size.width > px(0.)
            && b.size.height > px(0.)
            && b.center().y < px(820.)
            && b.center().y > px(0.),
        "{selector} 位置异常 {b:?}"
    );
    vcx.simulate_click(b.center(), Modifiers::default());
    settle(vcx);
}

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn send(shell: &Entity<HarnessAppShell>, vcx: &mut VisualTestContext, input: &str) {
    click(vcx, "comp-input-wrap");
    vcx.simulate_input(input);
    settle(vcx);
    let value = |vcx: &VisualTestContext| {
        vcx.read(|cx| {
            shell
                .read(cx)
                .chat
                .read(cx)
                .composer
                .read(cx)
                .textarea
                .read(cx)
                .value()
                .to_string()
        })
    };
    assert_eq!(value(vcx), input, "输入框必须实际收到文本");
    click(vcx, "comp-send-btn");
    assert!(value(vcx).is_empty(), "提交后输入框应清空");
}

#[gpui_kit::test]
async fn j01_composer_round_trip(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut h) = boot_fullstack(cx);
    h.model.push_reply(FakeModelReply::TextDeltas(vec![
        "reply-".into(),
        "一".into(),
    ]));
    send(&shell, &mut vcx, "round-trip-甲");
    let sid = h.wait_bound(&mut vcx, None);
    wait_until(&mut vcx, &mut h.events, Some(&h.model), |vcx| {
        vcx.read(|cx| {
            let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
            assert!(st.last_error().is_none(), "宿主报错 {:?}", st.last_error());
            st.turns()
                .last()
                .is_some_and(|t| t.status == TurnRunStatus::Done)
        })
    });
    let requests = h.model.recorded_requests();
    assert!(
        requests
            .iter()
            .any(|r| r.method == "POST" && r.body.contains("round-trip-甲"))
    );
    vcx.read(|cx| {
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(st.loaded_session_id(), Some(sid.as_str()));
        assert_eq!(st.turns().len(), 1);
        let turn = &st.turns()[0];
        assert_eq!(
            turn.complete_status,
            Some(zhuye_protocol::TurnStatus::Success)
        );
        assert!(
            turn.items
                .iter()
                .any(|i| matches!(i, TurnItem::UserText {text} if text == "round-trip-甲"))
        );
        assert!(turn.items.iter().any(
            |i| matches!(i, TurnItem::AssistantText {text, streaming:false} if text == "reply-一")
        ));
    });
    let list = vcx.debug_bounds("zhuye-message-list").unwrap();
    assert!(
        list.size.height > px(0.)
            && list.bottom() <= vcx.debug_bounds("comp-card-root").unwrap().top() + px(1.)
    );
    assert!(vcx.debug_bounds("comp-stop").is_none());
}

fn post_chat(base_url: &str, body: &str) -> String {
    let addr = base_url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(addr).expect("连接假模型");
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

#[test]
fn fake_model_records_request_and_writes_chunked_sse() {
    let model = FakeOpenAiModel::start();
    model.push_reply(FakeModelReply::TextDeltas(vec!["你".into(), "好".into()]));
    model.push_reply(FakeModelReply::ThinkingDeltas {
        thinking: vec!["先想".into()],
        text: vec!["再答".into()],
    });
    model.push_reply(FakeModelReply::ToolCall {
        name: "read".into(),
        arguments: serde_json::json!({"path": "a.rs"}),
    });
    model.push_reply(FakeModelReply::HttpError {
        status: 429,
        body: "{\"error\":\"rate\"}".into(),
    });
    model.push_reply(FakeModelReply::DisconnectAfter {
        frames: vec!["data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\n".into()],
    });

    let text = post_chat(
        model.base_url(),
        "{\"model\":\"fullstack-fake\",\"stream\":true}",
    );
    assert!(text.contains("你") && text.contains("好"), "{text}");
    assert!(text.contains("data: [DONE]"), "{text}");

    let thinking = post_chat(model.base_url(), "{\"stream\":true,\"n\":2}");
    assert!(thinking.contains("reasoning_content"), "{thinking}");
    assert!(thinking.contains("再答"), "{thinking}");

    let tool = post_chat(model.base_url(), "{\"stream\":true,\"n\":3}");
    assert!(tool.contains("tool_calls"), "{tool}");
    assert!(tool.contains("read"), "{tool}");

    let err = post_chat(model.base_url(), "{\"stream\":true,\"n\":4}");
    assert!(err.contains("429"), "{err}");

    let cut = post_chat(model.base_url(), "{\"stream\":true,\"n\":5}");
    assert!(cut.contains("半截"), "{cut}");
    assert!(!cut.contains("data: [DONE]"), "{cut}");

    let recorded = model.recorded_requests();
    assert_eq!(recorded.len(), 5);
    assert!(recorded[0].body.contains("fullstack-fake"));
}

#[test]
fn fake_model_hangs_until_test_releases() {
    let model = FakeOpenAiModel::start();
    model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"前半\"}}]}\n\n".into(),
        ],
        frames_after_release: vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"后半\"}}]}\n\n".into(),
        ],
    });
    let base = model.base_url().to_string();
    let handle = std::thread::spawn(move || post_chat(&base, "{\"stream\":true}"));
    std::thread::sleep(Duration::from_millis(80));
    assert!(!handle.is_finished(), "挂起期间请求不得提前结束");
    model.release();
    let body = handle.join().expect("假模型请求线程");
    assert!(body.contains("前半") && body.contains("后半"), "{body}");
    assert!(body.contains("data: [DONE]"), "{body}");
}

#[gpui_kit::test]
async fn boot_for_test_does_not_ingest_host_events(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let vcx = gpui_kit::VisualTestContext::from_window(win, cx);
    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());
    let _ = host.agent.global_event_tx().send(Event::new(
        "",
        EventMsg::GuardStats(GuardStatsEvent {
            enabled: true,
            definitions_blocked: 7,
            definitions_reviewed: 0,
            outputs_blocked: 0,
            outputs_reviewed: 0,
        }),
    ));
    for _ in 0..8 {
        host.block_on(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
        });
        vcx.executor().advance_clock(Duration::from_millis(9));
        vcx.run_until_parked();
    }
    vcx.read(|cx| {
        let stats = cx
            .global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .guard_stats()
            .cloned();
        assert!(
            stats.is_none(),
            "常规 boot_for_test 不得启动事件泵，宿主事件不应进入 store"
        );
    });
}

#[gpui_kit::test]
async fn pumped_boot_delivers_host_event_into_store(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness_with_pump(cx);
    let win = cx.windows()[0];
    let mut vcx = gpui_kit::VisualTestContext::from_window(win, cx);
    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());
    let mut events = super::ScopedEventLog::subscribe(&host);
    let _ = host.agent.global_event_tx().send(Event::new(
        "",
        EventMsg::GuardStats(GuardStatsEvent {
            enabled: true,
            definitions_blocked: 3,
            definitions_reviewed: 0,
            outputs_blocked: 0,
            outputs_reviewed: 0,
        }),
    ));
    wait_until(&mut vcx, &mut events, None, |vcx| {
        vcx.read(|cx| {
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .guard_stats()
                .is_some_and(|s| s.definitions_blocked == 3)
        })
    });
}

#[gpui_kit::test]
async fn wait_timeout_prints_turns_events_and_requests(cx: &mut TestAppContext) {
    let (_shell, mut vcx, mut harness) = boot_fullstack(cx);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_until_rounds(
            &mut vcx,
            &mut harness.events,
            Some(&harness.model),
            2,
            &mut |_| false,
        );
    }));
    let err = result.expect_err("超时必须 panic");
    let msg = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_default();
    assert!(msg.contains("全栈等待超时"), "{msg}");
    assert!(msg.contains("回合列表"), "{msg}");
    assert!(msg.contains("最近事件"), "{msg}");
    assert!(msg.contains("假模型已收请求"), "{msg}");
}

#[test]
fn bound_workspace_aliases_match_session_path_after_tempdir_removed() {
    let dir = tempfile::tempdir().expect("temp workspace");
    let raw = dir.path().to_path_buf();
    let aliases = super::workspace_aliases(&raw);
    let session_ws = raw.to_string_lossy().into_owned();
    let canonical = raw
        .canonicalize()
        .expect("tempdir canonicalize")
        .to_string_lossy()
        .into_owned();
    // 夹具 Drop 时 TempDir 往往先于 harness 释放，清理必须在目录消失后仍能对上会话路径。
    drop(dir);
    assert!(
        super::workspace_matches_any(&session_ws, &aliases),
        "删除后仍应按原文路径回收会话: {session_ws}"
    );
    assert!(
        super::workspace_matches_any(&canonical, &aliases),
        "删除后仍应按规范路径回收会话: {canonical}"
    );
}

#[cfg(unix)]
#[test]
fn bound_workspace_aliases_match_symlink_path_after_target_removed() {
    let base = tempfile::tempdir().expect("symlink base");
    let real = base.path().join("real-ws");
    let link = base.path().join("link-ws");
    std::fs::create_dir(&real).expect("real workspace");
    std::os::unix::fs::symlink(&real, &link).expect("symlink workspace");
    let aliases = super::workspace_aliases(&link);
    let session_ws = link.to_string_lossy().into_owned();
    std::fs::remove_dir_all(&real).expect("remove real workspace");
    let _ = std::fs::remove_file(&link);
    assert!(
        super::workspace_matches_any(&session_ws, &aliases),
        "符号链接工作区在目标删除后仍应按记录别名匹配: {session_ws}"
    );
}
