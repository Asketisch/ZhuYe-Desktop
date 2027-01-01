//! 全栈用例：分块流式、排队发送、未完成提示、会话切换隔离。

use gpui_kit::TestAppContext;
use zhuye_protocol::TurnStatus;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, current_turns, loaded_session_id, send_composer, sse_text_frame,
    visible_turn_text, wait_chat_bound, wait_last_turn_settled, wait_visible_text,
};
use super::{boot_fullstack, wait_until};
use crate::stores::queue::select_queued_for_active_session;
use crate::stores::{AgentStoreHandle, TurnRunStatus};
use crate::ui::nav::{NavController, NavHandle, NavRoute};

#[gpui_kit::test]
async fn chunked_stream_shows_final_text_and_completes_turn(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::TextDeltas(vec![
        "第一段".into(),
        "第二段完成".into(),
    ]));

    send_composer(&mut vcx, &shell, "请分两段回复");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "第一段第二段完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "完成后消息列表应仍在窗口中"
    );
    let turns = current_turns(&mut vcx);
    let last = turns.last().expect("应有回合");
    assert_eq!(last.status, TurnRunStatus::Done);
    assert_eq!(last.complete_status, Some(TurnStatus::Success));
    let visible = visible_turn_text(&turns);
    assert!(
        visible.contains("第一段第二段完成"),
        "消息列表应展示两段拼接后的最终文本: {visible}"
    );
    // 检查名：流式正文出现且回合完成
    assert!(
        visible.contains("第一段第二段完成") && last.status == TurnRunStatus::Done,
        "流式正文 status=completed: {visible}"
    );
}

#[gpui_kit::test]
async fn send_while_running_queues_then_auto_sends_after_success(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![sse_text_frame("首轮进行中")],
        frames_after_release: vec![sse_text_frame("首轮结束")],
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["队列消息已发出".into()]));

    send_composer(&mut vcx, &shell, "先跑第一轮");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "首轮进行中");

    send_composer(&mut vcx, &shell, "第二轮排队");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("queued-strip").is_some(),
    );
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        let queued = select_queued_for_active_session(store.state());
        assert_eq!(queued.len(), 1, "运行中再发应进入当前会话队列");
        assert!(queued[0].preview.contains("第二轮排队"));
    });

    harness.model.release();
    wait_visible_text(&mut vcx, &mut harness, "队列消息已发出");
    wait_last_turn_settled(&mut vcx, &mut harness);

    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(
            select_queued_for_active_session(store.state()).is_empty(),
            "首轮成功后队列应被自动排空"
        );
        assert!(store.state().turns().len() >= 2, "队列消息应真正开出第二轮");
    });
    assert!(
        vcx.debug_bounds("queued-strip").is_none(),
        "排空后排队条应从界面消失"
    );
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(visible.contains("第二轮排队"), "{visible}");
    assert!(visible.contains("队列消息已发出"), "{visible}");
    // 检查名：运行中再发进入队列
    assert!(current_turns(&mut vcx).len() >= 2, "队列消息应真正开出第二轮");
    // 检查名：首轮成功后自动发出队列消息
    assert!(visible.contains("队列消息已发出"), "队列消息 status=completed: {visible}");
}

#[gpui_kit::test]
async fn unsuccessful_terminal_state_shows_incomplete_hint(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![sse_text_frame("尚未完成的输出")],
        frames_after_release: vec![sse_text_frame("不应再出现")],
    });

    send_composer(&mut vcx, &shell, "请开始长输出");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "尚未完成的输出");

    let agent = harness.host.agent.clone();
    vcx.update(|_, cx| {
        cx.global::<AgentStoreHandle>().0.clone().update(cx, |store, _| {
            store.interrupt(None, agent);
        });
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            current_turns(vcx)
                .last()
                .is_some_and(|t| t.status == TurnRunStatus::Aborted)
        },
    );
    harness.model.release();

    let turn_id = current_turns(&mut vcx)
        .last()
        .expect("中止后仍应保留回合")
        .id
        .clone();
    let notice: &'static str =
        Box::leak(format!("turn-aborted-notice-{turn_id}").into_boxed_str());
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        move |vcx| vcx.debug_bounds(notice).is_some(),
    );
    assert!(
        vcx.debug_bounds(notice).is_some(),
        "非成功终态应在消息列表渲染未完成提示"
    );
    let last = current_turns(&mut vcx)
        .last()
        .cloned()
        .expect("中止后仍应保留回合");
    assert_eq!(last.status, TurnRunStatus::Aborted);
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "未完成提示应出现在消息列表内"
    );
    // 检查名：非成功终态出现未完成提示
    assert!(
        last.status == TurnRunStatus::Aborted && vcx.debug_bounds(notice).is_some(),
        "非成功终态 status 出现未完成提示"
    );
}

#[gpui_kit::test]
async fn switching_session_keeps_original_stream_out_of_current_window(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![sse_text_frame("SESSION_A_HEAD")],
        frames_after_release: vec![sse_text_frame("SESSION_A_TAIL_SECRET")],
    });

    send_composer(&mut vcx, &shell, "会话A开始");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "SESSION_A_HEAD");
    let sid_a = loaded_session_id(&mut vcx).expect("会话 A");

    vcx.update(|_, cx| {
        NavController::start_new_chat(cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            vcx.read(|cx| {
                let nav = cx.global::<NavHandle>().0.read(cx);
                matches!(nav.route, NavRoute::Home) && nav.active_session_id.is_none()
            }) && loaded_session_id(vcx).is_none()
        },
    );

    harness.model.release();
    for _ in 0..24 {
        super::drive_fullstack_round(&mut vcx, &mut harness.events);
    }

    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        !visible.contains("SESSION_A_HEAD") && !visible.contains("SESSION_A_TAIL_SECRET"),
        "切走后当前窗口不得出现原会话流式输出: {visible}"
    );
    assert!(
        vcx.debug_bounds("zhuye-home-hero").is_some(),
        "新建会话后应回到首页，而不是继续渲染原会话消息列表"
    );

    // 切回原会话后，先前被隔离到后台的流式输出应能重新出现。
    vcx.update(|_, cx| {
        NavController::open_session(sid_a.clone(), cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| loaded_session_id(vcx).as_deref() == Some(sid_a.as_str()),
    );
    wait_visible_text(&mut vcx, &mut harness, "SESSION_A_HEAD");
    wait_visible_text(&mut vcx, &mut harness, "SESSION_A_TAIL_SECRET");
    let restored = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        restored.contains("SESSION_A_HEAD") && restored.contains("SESSION_A_TAIL_SECRET"),
        "切回原会话后应恢复被隔离的流式输出: {restored}"
    );
}
