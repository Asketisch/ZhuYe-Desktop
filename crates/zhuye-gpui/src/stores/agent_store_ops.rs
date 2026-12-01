//! AgentStore 的交互回执响应、转向提交与新会话偏好同步动作。

use gpui_kit::{App, Context};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::McpElicitationResponse;
use zhuye_protocol::{
    AskUserAnswer, PlanApprovalChoice, PromptSelection, ReviewDecision, SteeringPriorityMirror,
    UserInputItem,
};

use super::agent_store::AgentStore;
use crate::stores::notify::active_pending_interaction_count;
use crate::stores::policy::{
    promote_new_session_prefs, read_permission_preference, read_prompt_selection,
};
use crate::stores::preferences::PreferencesStore;

impl AgentStore {
    /// 应答工具或 hook 审批请求并即时清理本地挂起条。
    pub fn respond_approval(
        &mut self,
        id: String,
        is_hook: bool,
        decision: ReviewDecision,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state.pending_approvals.retain(|a| a.id != id);
        agent.clone().spawn_task(async move {
            let res = if is_hook {
                services::agent::hook_approval(&agent, id, decision).await
            } else {
                services::agent::tool_approval(&agent, id, decision).await
            };
            if let Err(err) = res {
                tracing::error!(error = %err, "发送审批回执失败");
            }
        });
        cx.notify();
    }

    /// 应答结构化多选题（`AskUserQuestion`）。
    pub fn respond_question(
        &mut self,
        id: String,
        answers: AskUserAnswer,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state.pending_questions.retain(|q| q.id != id);
        agent.clone().spawn_task(async move {
            let _ = services::agent::ask_user_question_response_typed(&agent, id, answers).await;
        });
        cx.notify();
    }

    /// 应答自由文本询问（`ask_user`）。
    pub fn respond_ask_user(
        &mut self,
        id: String,
        text: String,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state.pending_ask_user.retain(|u| u.id != id);
        agent.clone().spawn_task(async move {
            let _ = services::agent::ask_user_input_response(&agent, id, text).await;
        });
        cx.notify();
    }

    /// 应答 Plan 模式请求/终稿审批。
    pub fn approve_plan(
        &mut self,
        id: String,
        choice: PlanApprovalChoice,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state.pending_plan = None;
        agent.clone().spawn_task(async move {
            let _ = services::agent::plan_approval(&agent, id, choice).await;
        });
        cx.notify();
    }

    /// 应答 MCP Elicitation 表单/URL 请求。
    pub fn respond_elicitation(
        &mut self,
        response: McpElicitationResponse,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state
            .pending_elicitations
            .retain(|e| e.id != response.id);
        agent.clone().spawn_task(async move {
            let _ = services::agent::mcp_elicitation_response(
                &agent,
                response.id,
                response.action,
                response.content,
            )
            .await;
        });
        cx.notify();
    }

    /// 转向消息（`Op::Steer`）。
    pub fn steer(
        &self,
        items: Vec<UserInputItem>,
        priority: Option<SteeringPriorityMirror>,
        agent: MinimalAgent,
    ) {
        agent.clone().spawn_task(async move {
            let _ = services::agent::steer_typed(&agent, priority.unwrap_or_default(), items).await;
        });
    }

    /// 新会话 ID 落定后转正 `'new'` 键偏好并同步恢复权限模式与提示词选择。
    pub fn sync_new_session_policies(
        &self,
        session_id: &str,
        has_records: bool,
        agent: &MinimalAgent,
        cx: &App,
    ) {
        let Some(prefs) = cx.try_global::<PreferencesStore>() else {
            return;
        };
        promote_new_session_prefs(prefs, session_id);
        if !has_records
            && let Some(mode) = read_permission_preference(prefs, Some(session_id))
            && mode != self.state.permission_mode
        {
            let agent_clone = agent.clone();
            agent.spawn_task(async move {
                let _ = services::agent::set_permission_mode(&agent_clone, &mode).await;
            });
        }
        if let Some(sel) = read_prompt_selection(prefs, Some(session_id)) {
            let agent_clone = agent.clone();
            agent.spawn_task(async move {
                let _ = services::prompts::prompt_command(
                    &agent_clone,
                    zhuye_protocol::op_prompt::PromptAction::Select {
                        selection: Some(sel),
                    },
                )
                .await;
            });
        } else {
            let _ = PromptSelection::Default;
        }
    }

    pub(crate) fn pending_interaction_count(&self) -> usize {
        active_pending_interaction_count(&self.state, self.background.total_pending_count())
    }
}
