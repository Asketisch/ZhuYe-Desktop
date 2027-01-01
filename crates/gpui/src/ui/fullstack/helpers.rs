//! 全栈用例共享驱动：工作区、发送、点击、回合可见文本与等待收口。

use gpui_kit::{Entity, Modifiers, VisualTestContext};
use zhuye_protocol::{ApprovalPolicy, PermissionMode, ThreadId};

use super::{FullstackHarness, wait_until};
use crate::stores::{AgentStoreHandle, Turn, TurnItem, TurnRunStatus};
use crate::ui::HarnessAppShell;
use crate::ui::nav::{NavHandle, NavRoute};
use crate::stores::session_effects::apply_permission_selection;

/// 绑定临时工作区，保证会话落盘与 PlanWrite 有确定根目录。
pub(super) fn bind_workspace(harness: &FullstackHarness, dir: &std::path::Path) {
    harness.host.agent.set_workspace(dir.to_path_buf());
    harness.remember_workspace(dir);
}

/// 在输入框写入正文并提交，走与用户相同的 Composer 通路。
pub(super) fn send_composer(
    vcx: &mut VisualTestContext,
    shell: &Entity<HarnessAppShell>,
    text: &str,
) {
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |st, cx| {
                st.set_value(text, window, cx);
            });
            comp.submit(window, cx);
        });
    });
}

/// 点击带 debug_selector 的控件。
pub(super) fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在控件 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
}

/// 把审批策略切到询问档，确保工具调用会弹出审批卡。
pub(super) fn set_prompt_approval(vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        apply_permission_selection(
            PermissionMode::Prompt,
            Some(ApprovalPolicy::Prompt),
            true,
            cx,
        );
    });
}

/// 把审批策略切到完全访问，避免子代理工具卡在审批闸门。
pub(super) fn set_full_access(vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        apply_permission_selection(
            PermissionMode::Auto,
            Some(ApprovalPolicy::FullAccess),
            true,
            cx,
        );
    });
}

/// 进入 Plan 模式并要求首轮提交把偏好同步到宿主。
pub(super) fn set_plan_mode(vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| {
        apply_permission_selection(PermissionMode::Plan, None, true, cx);
    });
}

/// 当前窗口回合列表快照。
pub(super) fn current_turns(vcx: &mut VisualTestContext) -> Vec<Turn> {
    vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .turns()
            .to_vec()
    })
}

/// 拼接回合里用户可见的正文（用户句、助手句、工具输出）。
pub(super) fn visible_turn_text(turns: &[Turn]) -> String {
    let mut out = String::new();
    for turn in turns {
        for item in &turn.items {
            match item {
                TurnItem::UserText { text }
                | TurnItem::AssistantText { text, .. }
                | TurnItem::Thinking { text, .. }
                | TurnItem::SystemNote { text }
                | TurnItem::ToolOutput { text, .. } => {
                    out.push_str(text);
                    out.push('\n');
                }
                TurnItem::ToolCall { tool_name, .. } => {
                    out.push_str(tool_name);
                    out.push('\n');
                }
                _ => {}
            }
        }
    }
    out
}

/// 当前加载的会话 ID。
pub(super) fn loaded_session_id(vcx: &mut VisualTestContext) -> Option<String> {
    vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .loaded_session_id()
            .map(str::to_owned)
    })
}

/// 等待消息列表出现，并且最近一轮进入终态。
pub(super) fn wait_last_turn_settled(
    vcx: &mut VisualTestContext,
    harness: &mut FullstackHarness,
) {
    wait_until(vcx, &mut harness.events, Some(&harness.model), |vcx| {
        let settled = vcx.read(|cx| {
            let store = cx.global::<AgentStoreHandle>().0.read(cx);
            store
                .state()
                .turns()
                .last()
                .is_some_and(|t| t.status != TurnRunStatus::Streaming)
        });
        settled && vcx.debug_bounds("zhuye-message-list").is_some()
    });
}

/// 等待当前窗口出现指定可见文本。
pub(super) fn wait_visible_text(
    vcx: &mut VisualTestContext,
    harness: &mut FullstackHarness,
    needle: &str,
) {
    wait_until(vcx, &mut harness.events, Some(&harness.model), |vcx| {
        visible_turn_text(&current_turns(vcx)).contains(needle)
    });
}

/// 等待导航进入对话页且会话已绑定。
pub(super) fn wait_chat_bound(vcx: &mut VisualTestContext, harness: &mut FullstackHarness) {
    wait_until(vcx, &mut harness.events, Some(&harness.model), |vcx| {
        vcx.read(|cx| {
            let nav = cx.global::<NavHandle>().0.read(cx);
            matches!(nav.route, NavRoute::Chat) && nav.active_session_id.is_some()
        })
    });
}

/// 解析当前会话为 ThreadId，供读盘回放。
pub(super) fn require_session_tid(vcx: &mut VisualTestContext) -> ThreadId {
    let sid = loaded_session_id(vcx).expect("当前窗口应已绑定会话");
    ThreadId::parse_str(&sid).expect("会话 ID 应为合法 ThreadId")
}

/// 把一段正文包装成假模型挂起脚本可用的 SSE 帧。
pub(super) fn sse_text_frame(part: &str) -> String {
    format!(
        "data: {}\n\n",
        serde_json::json!({
            "id": "chatcmpl-fullstack",
            "model": "fullstack-fake",
            "choices": [{
                "index": 0,
                "delta": { "content": part },
                "finish_reason": null
            }]
        })
    )
}
