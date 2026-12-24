//! 引擎挂起交互快照到合成协议事件的转换（对齐 `src/stores/agent/pendingGates.ts`）。

use std::collections::HashSet;
use std::path::PathBuf;

use zhuye_protocol::event_msg::{
    ApprovalKind, ApprovalRequestEvent, AskUserInputEvent, AskUserQuestionEvent, EventMsg,
    InteractionKind, McpElicitationEvent, McpElicitationKind, PendingInteraction, PlanReadyEvent,
    PlanRequestEvent,
};
use zhuye_protocol::{PlanId, Question, RiskLevel};

/// 将后端 `PendingInteraction` 快照行转换为等效前端协议事件，复走 `reduce_event` 单一通路。
pub fn gate_to_synthetic_event(gate: &PendingInteraction) -> Option<EventMsg> {
    let payload = gate.payload.as_object();
    let parse_risk = || {
        payload
            .and_then(|p| p.get("risk"))
            .and_then(|v| serde_json::from_value::<RiskLevel>(v.clone()).ok())
            .unwrap_or(RiskLevel::Medium)
    };
    match &gate.kind {
        InteractionKind::Tool { tool_name } => {
            let name = payload
                .and_then(|p| p.get("tool_name").and_then(|v| v.as_str()))
                .unwrap_or(tool_name)
                .to_string();
            let args = payload
                .and_then(|p| p.get("args").cloned())
                .unwrap_or_else(|| {
                    serde_json::json!({
                        "summary": gate.summary
                    })
                });
            Some(EventMsg::ApprovalRequest(ApprovalRequestEvent {
                request_id: gate.request_id.clone(),
                kind: ApprovalKind::Tool {
                    tool_name: name,
                    args,
                },
                risk: parse_risk(),
                source_role: None,
                source_session_id: None,
            }))
        }
        InteractionKind::Hook { hook_name } => {
            let name = payload
                .and_then(|p| p.get("hook_name").and_then(|v| v.as_str()))
                .unwrap_or(hook_name)
                .to_string();
            let preview = payload
                .and_then(|p| p.get("decision_preview").and_then(|v| v.as_str()))
                .unwrap_or(&gate.summary)
                .to_string();
            Some(EventMsg::ApprovalRequest(ApprovalRequestEvent {
                request_id: gate.request_id.clone(),
                kind: ApprovalKind::Hook {
                    hook_name: name,
                    decision_preview: preview,
                },
                risk: parse_risk(),
                source_role: None,
                source_session_id: None,
            }))
        }
        InteractionKind::Question => {
            let questions: Vec<Question> = payload
                .and_then(|p| p.get("questions"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            if questions.is_empty() {
                return None;
            }
            Some(EventMsg::AskUserQuestion(AskUserQuestionEvent {
                request_id: gate.request_id.clone(),
                questions,
            }))
        }
        InteractionKind::AskUser => {
            let prompt = payload
                .and_then(|p| p.get("prompt").and_then(|v| v.as_str()))
                .unwrap_or(&gate.summary)
                .to_string();
            let secret = payload.and_then(|p| p.get("secret").and_then(|v| v.as_bool()));
            let placeholder = payload
                .and_then(|p| p.get("placeholder").and_then(|v| v.as_str()))
                .map(str::to_string);
            Some(EventMsg::AskUserInput(AskUserInputEvent {
                request_id: gate.request_id.clone(),
                prompt,
                secret,
                placeholder,
            }))
        }
        InteractionKind::Plan { plan_id } => {
            let pid = plan_id
                .parse::<PlanId>()
                .or_else(|_| gate.request_id.parse::<PlanId>())
                .ok()?;
            if let Some(markdown) = payload.and_then(|p| p.get("markdown").and_then(|v| v.as_str()))
            {
                let path = payload
                    .and_then(|p| p.get("path").and_then(|v| v.as_str()))
                    .map(PathBuf::from);
                return Some(EventMsg::PlanReady(PlanReadyEvent {
                    plan_id: pid,
                    markdown: markdown.to_string(),
                    path,
                }));
            }
            let task = payload
                .and_then(|p| p.get("task").and_then(|v| v.as_str()))
                .unwrap_or(&gate.summary)
                .to_string();
            Some(EventMsg::PlanRequest(PlanRequestEvent {
                plan_id: pid,
                task,
            }))
        }
        InteractionKind::McpElicitation { server } => {
            let server = payload
                .and_then(|p| p.get("server").and_then(|v| v.as_str()))
                .unwrap_or(server)
                .to_string();
            let message = payload
                .and_then(|p| p.get("message").and_then(|v| v.as_str()))
                .unwrap_or(&gate.summary)
                .to_string();
            let kind: McpElicitationKind = payload
                .and_then(|p| p.get("kind"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())?;
            Some(EventMsg::McpElicitation(McpElicitationEvent {
                request_id: gate.request_id.clone(),
                server,
                message,
                kind,
            }))
        }
    }
}

/// 过滤已在前端投影中的重复请求，转为按顺序重放的合成事件清单。
pub fn gates_to_synthetic_events(
    gates: &[PendingInteraction],
    known_ids: &[String],
) -> Vec<EventMsg> {
    let seen: HashSet<&str> = known_ids.iter().map(String::as_str).collect();
    gates
        .iter()
        .filter(|g| !seen.contains(g.request_id.as_str()))
        .filter_map(gate_to_synthetic_event)
        .collect()
}

/// 当会话已处于 `plan` 模式时，忽略陈旧的「是否进入 Plan 模式」请求快照。
pub fn filter_stale_plan_request_gates<'a>(
    gates: &'a [PendingInteraction],
    permission_mode: &str,
) -> Vec<&'a PendingInteraction> {
    if permission_mode != "plan" {
        return gates.iter().collect();
    }
    gates
        .iter()
        .filter(|g| {
            let InteractionKind::Plan { .. } = &g.kind else {
                return true;
            };
            // 有 markdown 载荷属于 PlanReady（审批计划终稿），必须保留。
            g.payload.get("markdown").and_then(|v| v.as_str()).is_some()
        })
        .collect()
}
