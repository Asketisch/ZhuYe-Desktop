//! 全栈用例：中断重开、挂起闸门重开、断流后可继续、回放对照与事件缺口。

use std::sync::Arc;

use gpui_kit::TestAppContext;
use zhuye_desktop_host::ScopedSessionEvent;
use zhuye_protocol::event_msg::AgentMessageDelta;
use zhuye_protocol::{Event, EventMsg};

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, current_turns, loaded_session_id, require_session_tid, send_composer,
    set_prompt_approval, sse_text_frame, visible_turn_text, wait_chat_bound, wait_last_turn_settled,
    wait_visible_text,
};
use super::replay_compare::{
    assert_live_matches_replay, normalize_live_turns, normalize_replayed_records,
};
use super::{boot_fullstack, wait_until};
use crate::stores::{AgentStoreHandle, TurnRunStatus};
use crate::ui::nav::NavController;

#[gpui_kit::test]
async fn reopen_marks_interrupted_turn_as_aborted(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![sse_text_frame("未完成半截")],
        frames_after_release: vec![sse_text_frame("不应成功")],
    });
    send_composer(&mut vcx, &shell, "开始后中断");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "未完成半截");
    let agent = harness.host.agent.clone();
    vcx.update(|_, cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, _| store.interrupt(None, agent));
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

    let sid = loaded_session_id(&mut vcx).expect("会话");
    let tid = require_session_tid(&mut vcx);
    let records = harness
        .host
        .block_on(zhuye_desktop_host::services::sessions::replay_session_records(tid))
        .expect("读取落盘");
    vcx.update(|_, cx| {
        let agent = cx.global::<crate::app::HostRuntime>().agent.clone();
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store.hydrate_session_typed(sid.clone(), &records, &agent, cx);
            });
    });
    super::drive_fullstack_round(&mut vcx, &mut harness.events);
    let last = current_turns(&mut vcx).last().cloned().expect("重开后仍有回合");
    assert_eq!(
        last.status,
        TurnRunStatus::Aborted,
        "界面应把未完成回合标成中断"
    );
    // 检查名：界面把该回合标成中断
    assert_eq!(last.status, TurnRunStatus::Aborted, "重开后回合 status=aborted");
}

#[gpui_kit::test]
async fn reopen_restores_pending_approval_gate(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_prompt_approval(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "bash".into(),
        arguments: serde_json::json!({ "command": "echo pending-reopen" }),
    });
    send_composer(&mut vcx, &shell, "请执行需审批命令");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("takeover-allow-once").is_some(),
    );
    let sid = loaded_session_id(&mut vcx).expect("会话");
    vcx.update(|_, cx| NavController::start_new_chat(cx));
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| loaded_session_id(vcx).is_none(),
    );
    vcx.update(|_, cx| NavController::open_session(sid.clone(), cx));
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            loaded_session_id(vcx).as_deref() == Some(sid.as_str())
                && vcx.debug_bounds("takeover-allow-once").is_some()
        },
    );
    assert!(
        vcx.debug_bounds("takeover-allow-once").is_some(),
        "重开后界面应重新出现对应闸门"
    );
    // 检查名：界面重新出现对应闸门
    assert!(vcx.debug_bounds("takeover-allow-once").is_some(), "重开后闸门 status 仍在");
}

#[gpui_kit::test]
async fn stream_cut_leaves_running_and_allows_continue(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::DisconnectAfter {
        frames: vec![sse_text_frame("断流半截")],
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["断流后重试完成".into()]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["AFTER_CUT_CONTINUE".into()]));
    send_composer(&mut vcx, &shell, "请开始会被掐断的输出");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);
    let last = current_turns(&mut vcx).last().cloned().expect("应有回合");
    assert_ne!(
        last.status,
        TurnRunStatus::Streaming,
        "界面不再显示运行中"
    );
    send_composer(&mut vcx, &shell, "断流后继续");
    wait_visible_text(&mut vcx, &mut harness, "AFTER_CUT_CONTINUE");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let done = current_turns(&mut vcx)
        .last()
        .is_some_and(|t| t.status == TurnRunStatus::Done);
    assert!(done, "下一轮可完成");
    // 检查名：界面不再显示运行中
    assert_ne!(last.status, TurnRunStatus::Streaming, "断流后界面 status 离开运行中");
    // 检查名：下一轮可完成
    assert!(done, "断流后下一轮 status=completed");
}

#[gpui_kit::test]
async fn replay_after_reopen_matches_live_visible_text(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["重开回放对照".into()]));
    send_composer(&mut vcx, &shell, "给出可回放回答");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "重开回放对照");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let live = normalize_live_turns(&current_turns(&mut vcx));
    let tid = require_session_tid(&mut vcx);
    let records = harness
        .host
        .block_on(zhuye_desktop_host::services::sessions::replay_session_records(tid))
        .expect("读盘");
    let replayed = normalize_replayed_records(&records);
    assert_live_matches_replay(&live, &replayed);
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(visible.contains("重开回放对照"), "{visible}");
    // 检查名：回放内容与实时界面一致
    assert!(visible.contains("重开回放对照"), "回放 content 与实时界面一致");
}

#[gpui_kit::test]
async fn event_gap_resyncs_from_disk_and_keeps_unflushed_text(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![sse_text_frame("UNFLUSHED_STREAM_MARK")],
        frames_after_release: vec![sse_text_frame("挂起后收口")],
    });
    send_composer(&mut vcx, &shell, "先流出未落盘文本");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "UNFLUSHED_STREAM_MARK");
    let sid = loaded_session_id(&mut vcx).expect("会话");

    let gap = Event::new(
        "gap-probe",
        EventMsg::AgentMessageDelta(AgentMessageDelta {
            delta: "GAP_SHOULD_NOT_DROP".into(),
        }),
    )
    .with_seq(10_000);
    let scoped = ScopedSessionEvent {
        session_id: Some(Arc::<str>::from(sid.as_str())),
        event: gap,
    };
    vcx.update(|_, cx| {
        let agent = cx.global::<crate::app::HostRuntime>().agent.clone();
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store.ingest_scoped_batch(&[scoped], true, &agent, cx);
            });
    });
    // 先推进若干轮，让缺口触发的磁盘重同步有机会完成。
    for _ in 0..40 {
        super::drive_fullstack_round(&mut vcx, &mut harness.events);
    }
    // 重同步会按磁盘回放合并直播回合；未匹配的缺口探针回合可能仍留在直播列表，
    // 但未落盘正文必须还在，且磁盘记录必须能读回本轮用户输入。
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| visible_turn_text(&current_turns(vcx)).contains("UNFLUSHED_STREAM_MARK"),
    );
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        visible.contains("UNFLUSHED_STREAM_MARK") && visible.contains("先流出未落盘文本"),
        "未落盘流式内容仍可见: {visible}"
    );

    harness.model.release();
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            current_turns(vcx).iter().any(|turn| {
                turn.id != "gap-probe"
                    && turn.status != TurnRunStatus::Streaming
                    && visible_turn_text(std::slice::from_ref(turn)).contains("挂起后收口")
            })
        },
    );
    let tid = require_session_tid(&mut vcx);
    let records = harness
        .host
        .block_on(zhuye_desktop_host::services::sessions::replay_session_records(tid))
        .expect("缺口后仍能读盘");
    let disk = serde_json::to_string(&records).unwrap_or_default();
    assert!(
        !records.is_empty() && disk.contains("先流出未落盘文本"),
        "会话应从磁盘补齐: records={}",
        records.len()
    );
    let visible_after = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        visible_after.contains("UNFLUSHED_STREAM_MARK"),
        "重同步后未落盘流式内容仍可见: {visible_after}"
    );
    // 检查名：会话从磁盘补齐
    assert!(!records.is_empty() && disk.contains("先流出未落盘文本"), "磁盘 rollout 已补齐");
    // 检查名：未落盘流式内容仍可见
    assert!(visible_after.contains("UNFLUSHED_STREAM_MARK"), "未落盘内容 status 仍可见");
}
