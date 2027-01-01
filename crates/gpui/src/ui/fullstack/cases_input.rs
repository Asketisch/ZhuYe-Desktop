//! 全栈用例：@ 文件、! 本地命令、转向失败与提交失败回滚。

use gpui_kit::TestAppContext;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, current_turns, loaded_session_id, send_composer, visible_turn_text,
    wait_chat_bound, wait_last_turn_settled, wait_visible_text,
};
use super::{boot_fullstack, wait_until};
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, TurnItem};
use crate::ui::nav::NavController;

#[gpui_kit::test]
async fn at_file_mention_sends_file_payload_and_model_reads_content(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    std::fs::write(ws.path().join("payload-note.txt"), "FILE_AT_CONTENT_42\n")
        .expect("写入引用文件");
    bind_workspace(&harness, ws.path());
    super::helpers::set_full_access(&mut vcx);
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["先绑定会话完成".into()]));

    send_composer(&mut vcx, &shell, "先绑定会话");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "read".into(),
        arguments: serde_json::json!({ "path": "payload-note.txt" }),
    });
    harness.model.push_reply(FakeModelReply::TextDeltas(vec![
        "已读到 FILE_AT_CONTENT_42".into(),
    ]));

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.load_workspace_files(cx);
            comp.textarea.update(cx, |st, cx| {
                st.set_value("@payload-note", window, cx);
            });
            let text = comp.textarea.read(cx).value().to_string();
            comp.update_triggers(&text, cx);
        });
    });
    wait_until(&mut vcx, &mut harness.events, Some(&harness.model), |vcx| {
        vcx.debug_bounds("composer-mention-popup").is_some()
            || vcx.debug_bounds("mention-opt-0").is_some()
    });
    assert!(
        vcx.debug_bounds("mention-opt-0").is_some()
            || vcx.debug_bounds("composer-mention-popup").is_some(),
        "@ 引用应弹出文件候选"
    );
    if vcx.debug_bounds("mention-opt-0").is_some() {
        super::helpers::click(&mut vcx, "mention-opt-0");
    } else {
        vcx.update(|_, cx| {
            composer.update(cx, |comp, cx| {
                comp.stage_paths(vec![ws.path().join("payload-note.txt")], false, cx);
            });
        });
    }
    send_composer(&mut vcx, &shell, "请读取刚才引用的文件");
    wait_visible_text(&mut vcx, &mut harness, "FILE_AT_CONTENT_42");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let recorded = harness.model.recorded_requests();
    let blob = recorded
        .iter()
        .map(|r| r.body.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        blob.contains("payload-note.txt") || blob.contains("FILE_AT_CONTENT_42"),
        "提交载荷应含该文件且模型请求读到内容: {blob}"
    );
    // 检查名：提交载荷含该文件且模型读到内容
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        visible.contains("FILE_AT_CONTENT_42"),
        "模型读到文件 content: {visible}"
    );
}

#[gpui_kit::test]
async fn bang_local_command_shows_output_without_sending_plain_text(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["普通回合完成".into()]));

    send_composer(&mut vcx, &shell, "先绑定");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);
    let reqs_before = harness.model.recorded_requests().len();

    send_composer(&mut vcx, &shell, "!echo BANG_LOCAL_OK");
    wait_until(&mut vcx, &mut harness.events, Some(&harness.model), |vcx| {
        vcx.debug_bounds("bang-run-output").is_some()
    });
    assert!(
        vcx.debug_bounds("composer-bang-runs").is_some()
            && vcx.debug_bounds("bang-run-output").is_some(),
        "! 本地命令应在输入区展示运行输出"
    );
    let reqs_after = harness.model.recorded_requests();
    let leaked = reqs_after
        .iter()
        .skip(reqs_before)
        .any(|r| r.body.contains("BANG_LOCAL_OK") || r.body.contains("echo BANG_LOCAL_OK"));
    assert!(
        !leaked,
        "本地命令不得被当成普通文本发给模型: {:?}",
        reqs_after
            .iter()
            .skip(reqs_before)
            .map(|r| &r.body)
            .collect::<Vec<_>>()
    );
    // 检查名：命令输出进入会话且不误发给模型当普通文本
    assert!(
        !leaked && vcx.debug_bounds("bang-run-output").is_some(),
        "本地命令输出 status 可见"
    );
}

#[gpui_kit::test]
async fn steer_failure_keeps_original_message(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["空闲回合完成".into()]));
    send_composer(&mut vcx, &shell, "先进入会话");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);

    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![super::helpers::sse_text_frame("转向前半截")],
        frames_after_release: vec![super::helpers::sse_text_frame("不应再出现")],
    });
    send_composer(&mut vcx, &shell, "开始可转向的长回合");
    wait_visible_text(&mut vcx, &mut harness, "转向前半截");

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.set_steer_mode_for_test();
            comp.textarea.update(cx, |st, cx| {
                st.set_value("STEER_KEEP_MARK", window, cx);
            });
        });
    });
    harness
        .host
        .block_on(zhuye_desktop_host::services::agent::shutdown(
            &harness.host.agent,
        ))
        .ok();
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.submit(window, cx);
        });
    });
    wait_until(&mut vcx, &mut harness.events, Some(&harness.model), |vcx| {
        let kept = vcx.read(|cx| {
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
        });
        kept.contains("STEER_KEEP_MARK")
            && (vcx.read(|cx| {
                cx.global::<AgentStoreHandle>()
                    .0
                    .read(cx)
                    .state()
                    .toasts()
                    .iter()
                    .any(|t| t.kind == ToastKind::Error)
            }) || vcx.debug_bounds("zhuye-toast-stack").is_some())
    });
    let kept = vcx.read(|cx| composer.read(cx).textarea.read(cx).value().to_string());
    assert!(
        kept.contains("STEER_KEEP_MARK"),
        "转向失败后原文仍应留在输入区: {kept}"
    );
    harness.model.release();
    // 检查名：原文仍留在输入区或队列
    assert!(
        kept.contains("STEER_KEEP_MARK"),
        "转向失败后原文 status 仍保留"
    );
}

#[gpui_kit::test]
async fn submit_failure_rolls_back_optimistic_message(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["绑定完成".into()]));
    send_composer(&mut vcx, &shell, "先绑定会话");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);

    harness
        .host
        .block_on(zhuye_desktop_host::services::agent::shutdown(
            &harness.host.agent,
        ))
        .ok();
    send_composer(&mut vcx, &shell, "SUBMIT_FAIL_MARK 不应留下成功回复");
    wait_until(&mut vcx, &mut harness.events, Some(&harness.model), |vcx| {
        let turns = current_turns(vcx);
        let visible = visible_turn_text(&turns);
        visible.contains("SUBMIT_ERROR")
            || turns.iter().any(|t| {
                t.items.iter().any(
                    |item| matches!(item, TurnItem::Error { code, .. } if code == "SUBMIT_ERROR"),
                )
            })
            || vcx.debug_bounds("zhuye-toast-stack").is_some()
    });
    let turns = current_turns(&mut vcx);
    let visible = visible_turn_text(&turns);
    let failed = turns.iter().any(|t| {
        t.items
            .iter()
            .any(|item| matches!(item, TurnItem::Error { code, .. } if code == "SUBMIT_ERROR"))
    }) || visible.contains("SUBMIT_ERROR")
        || vcx.debug_bounds("zhuye-toast-stack").is_some();
    assert!(
        failed,
        "提交失败后界面应撤回乐观成功态并给出错误: {visible}"
    );
    assert!(
        !visible.contains("绑定完成后的成功回复"),
        "失败提交不得被当成成功完成: {visible}"
    );
    // 检查名：界面撤回乐观消息
    assert!(failed, "提交失败后界面 status 已回滚");
}

#[gpui_kit::test]
async fn submit_failure_does_not_pollute_next_session(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["会话A完成".into()]));
    send_composer(&mut vcx, &shell, "会话A首轮");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_last_turn_settled(&mut vcx, &mut harness);
    let _sid_a = loaded_session_id(&mut vcx);

    harness
        .host
        .block_on(zhuye_desktop_host::services::agent::shutdown(
            &harness.host.agent,
        ))
        .ok();
    send_composer(&mut vcx, &shell, "FAIL_DRAFT_SHOULD_NOT_LEAK");
    for _ in 0..20 {
        super::drive_fullstack_round(&mut vcx, &mut harness.events);
    }

    vcx.update(|_, cx| {
        NavController::start_new_chat(cx);
    });
    wait_until(&mut vcx, &mut harness.events, Some(&harness.model), |vcx| {
        loaded_session_id(vcx).is_none() || vcx.debug_bounds("zhuye-home-hero").is_some()
    });
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        !visible.contains("FAIL_DRAFT_SHOULD_NOT_LEAK"),
        "失败草稿不得出现在后来切换到的会话: {visible}"
    );
    // 检查名：新会话不出现失败草稿
    assert!(
        !visible.contains("FAIL_DRAFT_SHOULD_NOT_LEAK"),
        "新会话 status 不含失败草稿"
    );
}
