//! 全栈用例：工具审批、一次 429 不切组、计划审批发送失败回滚。

use gpui_kit::TestAppContext;
use zhuye_config::schema::{ModelGroupSection, RoutingSection};
use zhuye_protocol::PlanApprovalChoice;

use super::fake_model::FakeModelReply;
use super::helpers::{
    bind_workspace, click, current_turns, send_composer, set_plan_mode, set_prompt_approval,
    visible_turn_text, wait_chat_bound, wait_last_turn_settled, wait_visible_text,
};
use super::{boot_fullstack, wait_until};
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;

#[gpui_kit::test]
async fn tool_call_shows_approval_card_and_approve_continues(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_prompt_approval(&mut vcx);
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "bash".into(),
        arguments: serde_json::json!({ "command": "echo fullstack-approved" }),
    });
    harness.model.push_reply(FakeModelReply::TextDeltas(vec![
        "审批通过后继续完成".into(),
    ]));

    send_composer(&mut vcx, &shell, "请执行一条需要审批的命令");
    wait_chat_bound(&mut vcx, &mut harness);
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            vcx.debug_bounds("takeover-allow-once").is_some()
                && vcx.read(|cx| {
                    !cx.global::<AgentStoreHandle>()
                        .0
                        .read(cx)
                        .state()
                        .pending_approvals()
                        .is_empty()
                })
        },
    );
    assert!(
        vcx.debug_bounds("takeover-allow-once").is_some(),
        "工具调用应弹出审批卡"
    );

    click(&mut vcx, "takeover-allow-once");
    wait_visible_text(&mut vcx, &mut harness, "审批通过后继续完成");
    wait_last_turn_settled(&mut vcx, &mut harness);

    assert!(
        vcx.debug_bounds("takeover-allow-once").is_none(),
        "批准后审批卡应离开界面"
    );
    let visible = visible_turn_text(&current_turns(&mut vcx));
    assert!(visible.contains("审批通过后继续完成"), "{visible}");
}

#[gpui_kit::test]
async fn single_429_does_not_rewrite_current_model_group(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());

    // 声明备用组，确保若误把临时 429 当成耗尽就会真的切走。
    let mut cfg = harness.host.agent.read_cfg(|c| c.clone());
    cfg.model_group.push(ModelGroupSection {
        id: "fullstack-fallback".into(),
        endpoint: "openai".into(),
        api_key: Some("sk-fallback".into()),
        base_url: Some(harness.model.base_url().to_string()),
        model: Some("fullstack-fallback".into()),
        timeout_secs: Some(30),
        ..Default::default()
    });
    let mut routing = cfg.routing.clone().unwrap_or_else(RoutingSection::default);
    routing.main.fallbacks = vec!["fullstack-fallback".into()];
    cfg.routing = Some(routing);
    harness.host.agent.set_cfg_for_test(cfg);
    harness.host.block_on(harness.host.agent.install_agent_thread());

    harness.model.push_reply(FakeModelReply::HttpError {
        status: 429,
        body: r#"{"error":{"message":"rate limited","type":"rate_limit_error","code":"rate_limit_exceeded"}}"#
            .into(),
    });

    send_composer(&mut vcx, &shell, "触发一次临时限流");
    wait_chat_bound(&mut vcx, &mut harness);
    // 单凭据组一次 429 会进入约 60s 临时冷却；切组判决发生在 stream_error 之后，不必等冷却结束。
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            vcx.read(|cx| {
                cx.global::<AgentStoreHandle>()
                    .0
                    .read(cx)
                    .state()
                    .last_stream_error()
                    .is_some()
            })
        },
    );
    for _ in 0..16 {
        super::drive_fullstack_round(&mut vcx, &mut harness.events);
    }

    let active = harness
        .host
        .agent
        .read_cfg(|c| c.active.group.clone().unwrap_or_default());
    assert_eq!(active, "fullstack", "一次 429 不得改写当前模型组");
    assert!(
        vcx.debug_bounds("pick-model").is_some(),
        "模型选择胶囊应仍渲染在输入栏"
    );
    assert!(
        vcx.debug_bounds("zhuye-message-list").is_some(),
        "429 之后对话消息列表应仍在当前窗口"
    );
    vcx.read(|cx| {
        let tried = cx
            .global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .last_stream_error()
            .expect("429 应写入最近一次流错误");
        assert!(
            tried.iter().any(|t| t.outcome.contains("rate_limited")
                || t.outcome.contains("RateLimited")),
            "流错误应标记临时限流: {tried:?}"
        );
    });
    // 检查名：一次临时 429 不改写当前模型组
    assert_eq!(active, "fullstack", "429 后模型组 status 保持 fullstack");
}

#[gpui_kit::test]
async fn plan_approval_send_failure_restores_card_and_shows_error(cx: &mut TestAppContext) {
    let (shell, mut vcx, mut harness) = boot_fullstack(cx);
    let ws = tempfile::tempdir().expect("workspace");
    bind_workspace(&harness, ws.path());
    set_plan_mode(&mut vcx);

    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "PlanWrite".into(),
        arguments: serde_json::json!({
            "path": "fullstack-plan.md",
            "content": "# 全栈计划\n1. 只做审批失败回滚"
        }),
    });
    harness.model.push_reply(FakeModelReply::ToolCall {
        name: "ExitPlanMode".into(),
        arguments: serde_json::json!({
            "markdown": "# 全栈计划\n1. 只做审批失败回滚"
        }),
    });
    harness
        .model
        .push_reply(FakeModelReply::TextDeltas(vec!["计划已提交审批".into()]));

    send_composer(&mut vcx, &shell, "/plan 写一份只需审批的计划");
    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            vcx.debug_bounds("comp-plan-approval-bar").is_some()
                && vcx.read(|cx| {
                    cx.global::<AgentStoreHandle>()
                        .0
                        .read(cx)
                        .state()
                        .pending_plan()
                        .is_some()
                })
        },
    );
    let plan_id = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .pending_plan()
            .expect("应有挂起计划")
            .id
            .clone()
    });

    // 关掉宿主线程，使随后的计划审批发送失败。
    harness
        .host
        .block_on(zhuye_desktop_host::services::agent::shutdown(
            &harness.host.agent,
        ))
        .ok();

    let agent = harness.host.agent.clone();
    vcx.update(|_, cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .clone()
            .update(cx, |store, cx| {
                store.approve_plan(plan_id, PlanApprovalChoice::AutoMode, agent, cx);
            });
    });

    wait_until(
        &mut vcx,
        &mut harness.events,
        Some(&harness.model),
        |vcx| {
            let restored = vcx.read(|cx| {
                cx.global::<AgentStoreHandle>()
                    .0
                    .read(cx)
                    .state()
                    .pending_plan()
                    .is_some()
            });
            restored && vcx.debug_bounds("comp-plan-approval-bar").is_some()
        },
    );
    assert!(
        vcx.debug_bounds("zhuye-toast-stack").is_some(),
        "计划审批发送失败后应出现错误提示"
    );
    vcx.read(|cx| {
        let toasts = cx
            .global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .toasts()
            .to_vec();
        assert!(
            toasts.iter().any(|t| t.kind == ToastKind::Error
                && t.message.contains("计划审批发送失败")),
            "错误提示应说明计划审批发送失败: {toasts:?}"
        );
    });
}
