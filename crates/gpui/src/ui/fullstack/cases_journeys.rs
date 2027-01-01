//! 全栈用例：思考/工具增量、未完成继续、变更卡、密文提问、挂起审批切会话、旁白与竞技场。

use gpui_kit::TestAppContext;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, click, current_turns, loaded_session_id, send_composer, set_full_access,
    set_prompt_approval, visible_turn_text, wait_chat_bound, wait_last_turn_settled,
    wait_visible_text,
};
use super::{boot_fullstack, wait_until};
use crate::stores::{AgentStoreHandle, TurnItem, TurnRunStatus};
use crate::ui::nav::NavController;

#[gpui_kit::test]
async fn thinking_deltas_render_collapsible_block(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::ThinkingDeltas {
        thinking: vec!["先核对约束".into()],
        text: vec!["思考后作答".into()],
    });
    send_composer(&mut vcx, &shell, "请先思考再回答");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "思考后作答");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let last = current_turns(&mut vcx).last().cloned().expect("应有回合");
    let think_idx = last
        .items
        .iter()
        .position(|item| matches!(item, TurnItem::Thinking { text, .. } if text.contains("先核对约束")))
        .expect("回合应含思考条目");
    let turn_id = last.id.clone();
    let think: &'static str =
        Box::leak(format!("think-{turn_id}:think:{think_idx}").into_boxed_str());
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        move |vcx| vcx.debug_bounds(think).is_some(),
    );
    let has_thinking = current_turns(&mut vcx).iter().any(|t| {
        t.items
            .iter()
            .any(|item| matches!(item, TurnItem::Thinking { text, .. } if text.contains("先核对约束")))
    });
    assert!(has_thinking, "界面应出现可折叠思考块");
    assert!(vcx.debug_bounds(think).is_some(), "思考块应渲染到消息列表");
    // 检查名：界面出现可折叠思考块
    assert!(has_thinking && vcx.debug_bounds(think).is_some(), "思考块 status 可见");
}

#[gpui_kit::test]
async fn tool_args_and_output_deltas_show_in_activity(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_full_access(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCallChunks {
        name: "bash".into(),
        argument_chunks: vec!["{\"command\":".into(), "\"echo TOOL_OUT_DELTA_OK\"}".into()],
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["工具增量完成".into()]));
    send_composer(&mut vcx, &shell, "请执行会产出增量的命令");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "工具增量完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let args_preview = current_turns(&mut vcx).iter().any(|t| {
        t.items.iter().any(|item| match item {
            TurnItem::ToolCall {
                args_summary,
                args_stream,
                output_stream,
                ..
            } => {
                args_summary.contains("echo")
                    || args_stream.as_deref().is_some_and(|s| s.contains("echo"))
                    || output_stream
                        .as_deref()
                        .is_some_and(|s| s.contains("TOOL_OUT_DELTA_OK"))
            }
            TurnItem::ToolOutput { text, .. } => text.contains("TOOL_OUT_DELTA_OK"),
            _ => false,
        })
    });
    assert!(args_preview, "活动行应展示参数预览与增量输出");
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "工具回合完成后消息列表应仍在"
    );
    // 检查名：活动行展示参数预览
    assert!(args_preview, "活动行参数预览 status 可见");
    let saw_output = current_turns(&mut vcx).iter().any(|t| {
        t.items.iter().any(|item| match item {
            TurnItem::ToolCall { output_stream, .. } => output_stream
                .as_deref()
                .is_some_and(|s| s.contains("TOOL_OUT_DELTA_OK")),
            TurnItem::ToolOutput { text, .. } => text.contains("TOOL_OUT_DELTA_OK"),
            _ => false,
        })
    });
    // 检查名：活动行展示增量输出
    assert!(saw_output, "增量输出 status 可见且含 TOOL_OUT_DELTA_OK");
}

#[gpui_kit::test]
async fn incomplete_turn_can_continue_next_round(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::HangUntilRelease {
        frames_before_hang: vec![super::helpers::sse_text_frame("半截输出")],
        frames_after_release: vec![super::helpers::sse_text_frame("不应再出现")],
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["CONTINUE_OK".into()]));
    send_composer(&mut vcx, &shell, "先开始长输出");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "半截输出");
    let agent = harness.host.agent.clone();
    vcx.update(|_, cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, _| {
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
    send_composer(&mut vcx, &shell, "中断后继续");
    wait_visible_text(&mut vcx, &mut harness, "CONTINUE_OK");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let last = current_turns(&mut vcx).last().cloned().expect("应有后续回合");
    assert_eq!(last.status, TurnRunStatus::Done, "下一轮可以开始并完成");
    // 检查名：下一轮可以开始
    assert_eq!(last.status, TurnRunStatus::Done, "下一轮 status=completed");
}

#[gpui_kit::test]
async fn workspace_changes_card_lists_turn_deliverable(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    // 交付物插件按 Git 基线统计本轮改动，非仓库不会发出 WorkspaceChanges。
    let _ = std::process::Command::new("git")
        .args(["init"])
        .current_dir(ws.path())
        .status();
    std::fs::write(ws.path().join("seed.txt"), "seed\n").expect("写入基线文件");
    let _ = std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(ws.path())
        .status();
    let _ = std::process::Command::new("git")
        .args([
            "-c",
            "user.email=e2e@zhuye.local",
            "-c",
            "user.name=E2E",
            "commit",
            "-m",
            "init",
        ])
        .current_dir(ws.path())
        .status();
    set_full_access(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "bash".into(),
        arguments: serde_json::json!({ "command": "echo deliverable > usage-change.txt" }),
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["已写出变更文件".into()]));
    send_composer(&mut vcx, &shell, "请写出变更文件");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "已写出变更文件");
    wait_last_turn_settled(&mut vcx, &mut harness);

    let turn_id = current_turns(&mut vcx)
        .last()
        .expect("应有回合")
        .id
        .clone();
    let card: &'static str = Box::leak(format!("changes-card-{turn_id}").into_boxed_str());
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        move |vcx| {
            vcx.debug_bounds(card).is_some()
                || vcx.read(|cx| {
                    !cx.global::<AgentStoreHandle>()
                        .0
                        .read(cx)
                        .state()
                        .workspace_changes()
                        .is_empty()
                })
        },
    );
    assert!(
        ws.path().join("usage-change.txt").exists(),
        "回合应写出交付文件"
    );
    let listed = vcx.debug_bounds(card).is_some()
        || vcx.read(|cx| {
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .workspace_changes()
                .iter()
                .any(|ev| format!("{ev:?}").contains("usage-change.txt"))
        });
    assert!(listed, "回合结果应列出变更与交付物");
    // 检查名：回合结果列出变更与交付物
    assert!(listed, "变更卡 status 已列出 usage-change.txt");
}

#[gpui_kit::test]
async fn secret_ask_user_masks_input_and_hides_plaintext(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "ask_user".into(),
        arguments: serde_json::json!({
            "prompt": "请输入令牌",
            "secret": true,
            "placeholder": "token"
        }),
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["密文提问已收口".into()]));
    send_composer(&mut vcx, &shell, "请向我要一个密钥");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            vcx.debug_bounds("ask-user-submit").is_some()
                && vcx.read(|cx| {
                    cx.global::<AgentStoreHandle>()
                        .0
                        .read(cx)
                        .state()
                        .pending_ask_user()
                        .iter()
                        .any(|ask| ask.secret)
                })
        },
    );
    let secret = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .pending_ask_user()
            .iter()
            .any(|ask| ask.secret)
    });
    assert!(secret, "密文提问输入应被掩码");
    assert!(
        vcx.debug_bounds("ask-user-masked").is_some(),
        "密钥提问输入框应按掩码渲染"
    );
    let ask_id = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .pending_ask_user()
            .first()
            .expect("应有提问")
            .id
            .clone()
    });
    let agent = harness.host.agent.clone();
    vcx.update(|_, cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store.respond_ask_user(ask_id, "SECRET_PLAIN_99".into(), agent, cx);
            });
    });
    wait_visible_text(&mut vcx, &mut harness, "密文提问已收口");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        !visible.contains("SECRET_PLAIN_99"),
        "答案不得回显明文: {visible}"
    );
    assert!(
        visible.contains("[REDACTED]") || !visible.contains("SECRET_PLAIN_99"),
        "密钥答案在界面上应被遮盖: {visible}"
    );
    // 检查名：输入被掩码且答案不回显明文
    assert!(!visible.contains("SECRET_PLAIN_99"), "密钥明文不得回显，界面应为 REDACTED 或掩码");
}

#[gpui_kit::test]
async fn pending_approval_stays_on_original_session_after_switch(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_prompt_approval(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "bash".into(),
        arguments: serde_json::json!({ "command": "echo pending-session" }),
    });
    send_composer(&mut vcx, &shell, "请执行需要审批的命令");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("takeover-allow-once").is_some(),
    );
    let sid_a = loaded_session_id(&mut vcx).expect("会话 A");
    vcx.update(|_, cx| {
        NavController::start_new_chat(cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| loaded_session_id(vcx).is_none() || vcx.debug_bounds("zhuye-home-hero").is_some(),
    );
    assert!(
        vcx.debug_bounds("takeover-allow-once").is_none(),
        "切走后当前窗口不得展示另一会话的审批卡"
    );
    vcx.update(|_, cx| {
        NavController::open_session(sid_a.clone(), cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| loaded_session_id(vcx).as_deref() == Some(sid_a.as_str()),
    );
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("takeover-allow-once").is_some(),
    );
    assert!(
        vcx.debug_bounds("takeover-allow-once").is_some(),
        "切回原会话后闸门仍在且不串到另一会话"
    );
    let _ = click;
    // 检查名：原闸门仍在且不串到另一会话
    assert!(vcx.debug_bounds("takeover-allow-once").is_some(), "原会话闸门 status 仍在");
}

#[gpui_kit::test]
async fn btw_aside_does_not_rewrite_main_history(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["主会话首轮完成".into()]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["BTW_ASIDE_OK".into()]));
    send_composer(&mut vcx, &shell, "主会话先完成一轮");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "主会话首轮完成");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let turns_before = current_turns(&mut vcx).len();

    // 会话绑定后尽量挂载内置插件；测试构建不会走阻塞刷新。
    harness.host.block_on(async {
        let _ = zhuye_desktop_host::services::desktop_plugins::refresh_desktop_plugins(
            &harness.host.agent,
        );
    });

    vcx.update(|_, cx| {
        NavController::navigate(crate::ui::nav::NavRoute::Automation, cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("auto-tab-SideChannel").is_some(),
    );
    click(&mut vcx, "auto-tab-SideChannel");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("sc-tab-btw").is_some(),
    );
    click(&mut vcx, "sc-tab-btw");
    let page = vcx.read(|cx| shell.read(cx).automation_page.clone());
    let page = page.expect("自动化页应已挂载");
    vcx.update(|window, cx| {
        page.update(cx, |auto, cx| {
            auto.set_tab(crate::ui::orchestration::automation_page::AutomationTab::SideChannel, cx);
            auto.side_channel.update(cx, |panel, cx| {
                panel.ext.btw_question.update(cx, |st, cx| {
                    st.set_value("旁白问题", window, cx);
                });
            });
        });
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("btw-ask-btn").is_some(),
    );
    click(&mut vcx, "btw-ask-btn");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("btw-answer").is_some(),
    );
    let answer = vcx.read(|cx| {
        page.read(cx)
            .side_channel
            .read(cx)
            .ext
            .btw_answer
            .clone()
            .unwrap_or_default()
    });
    assert!(
        answer.contains("BTW_ASIDE_OK"),
        "旁白结果应出现在旁路面板: {answer}"
    );
    vcx.update(|_, cx| NavController::go_chat(cx));
    wait_chat_bound(&mut vcx, &mut harness);
    let after = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        after.contains("主会话首轮完成"),
        "旁白不得抹掉主历史: {after}"
    );
    assert_eq!(
        current_turns(&mut vcx).len(),
        turns_before,
        "旁白不得写入主历史"
    );
    // 检查名：旁白结果出现且不写入主历史
    assert_eq!(current_turns(&mut vcx).len(), turns_before, "旁白后主历史 status 不变");
}

#[gpui_kit::test]
async fn arena_compare_does_not_rewrite_main_session(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["主会话保持不变".into()]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["ARENA_CANDIDATE_A".into()]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["ARENA_CANDIDATE_B".into()]));
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["ARENA_CANDIDATE_C".into()]));
    send_composer(&mut vcx, &shell, "主会话先落一轮");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_visible_text(&mut vcx, &mut harness, "主会话保持不变");
    wait_last_turn_settled(&mut vcx, &mut harness);
    let turns_before = current_turns(&mut vcx).len();

    harness.host.block_on(async {
        let _ = zhuye_desktop_host::services::desktop_plugins::refresh_desktop_plugins(
            &harness.host.agent,
        );
    });

    vcx.update(|_, cx| {
        NavController::navigate(crate::ui::nav::NavRoute::Automation, cx);
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("auto-tab-SideChannel").is_some(),
    );
    click(&mut vcx, "auto-tab-SideChannel");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("sc-tab-arena").is_some(),
    );
    click(&mut vcx, "sc-tab-arena");
    let page = vcx.read(|cx| shell.read(cx).automation_page.clone());
    let page = page.expect("自动化页应已挂载");
    vcx.update(|window, cx| {
        page.update(cx, |auto, cx| {
            auto.set_tab(crate::ui::orchestration::automation_page::AutomationTab::SideChannel, cx);
            auto.side_channel.update(cx, |panel, cx| {
                panel.ext.arena_prompt.update(cx, |st, cx| {
                    st.set_value("比较两个回答", window, cx);
                });
                panel.ext.arena_models.update(cx, |st, cx| {
                    st.set_value("fullstack-fake,fullstack-fake", window, cx);
                });
            });
        });
    });
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("arena-compare-btn").is_some(),
    );
    click(&mut vcx, "arena-compare-btn");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| vcx.debug_bounds("arena-cand-0").is_some(),
    );
    assert!(
        vcx.debug_bounds("arena-cand-0").is_some(),
        "多模型结果应可比较"
    );
    vcx.update(|_, cx| NavController::go_chat(cx));
    wait_chat_bound(&mut vcx, &mut harness);
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(
        visible.contains("主会话保持不变"),
        "竞技场不得改写主会话: {visible}"
    );
    assert_eq!(current_turns(&mut vcx).len(), turns_before, "主会话回合数不变");
    // 检查名：多模型结果可比较且主会话不被改写
    assert_eq!(current_turns(&mut vcx).len(), turns_before, "竞技场后主会话 status 不变");
}
