//! AgentStore 的交互回执响应、转向提交与新会话偏好同步动作。

use std::time::Instant;

use gpui_kit::{App, Context};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::McpElicitationResponse;
use zhuye_protocol::{
    AskUserAnswer, Op, PlanApprovalChoice, PromptSelection, ReviewDecision, SteeringPriorityMirror,
    Submission, ThreadSettingsOverrides, UserInputItem,
};

use super::agent_store::AgentStore;
use crate::app::HostRuntime;
use crate::stores::notify::active_pending_interaction_count;
use crate::stores::policy::{
    clear_stale_prompt_selection, promote_new_session_prefs, read_approval_policy,
    read_permission_preference, read_prompt_selection,
};
use crate::stores::preferences::{NEW_SESSION_DRAFT_KEY, PreferencesStore};
use crate::stores::reducer::push_toast;
use crate::stores::session_effects::read_submit_policy_snapshot;
use crate::stores::turns::{append_item, mark_turn, user_attachments_from_items};
use crate::stores::types::{ToastKind, TurnItem, TurnRunStatus};
use crate::ui::nav::NavController;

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
        self.state.current.pending_approvals.retain(|a| a.id != id);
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
        self.state.current.pending_questions.retain(|q| q.id != id);
        crate::stores::turns_question::apply_optimistic_question_response(
            &mut self.state.current.turns,
            &id,
            &answers,
        );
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
        self.state.current.pending_ask_user.retain(|u| u.id != id);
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
        self.state.current.pending_plan = None;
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
            .current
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
        let pinned_policy = read_approval_policy(prefs, Some(session_id));
        if let Ok(tid) = zhuye_protocol::ThreadId::parse_str(session_id) {
            agent.set_pinned_approval_policy(Some(tid), pinned_policy);
        }
        if !has_records
            && let Some(mode) = read_permission_preference(prefs, Some(session_id))
            && mode != self.state.current.permission_mode
        {
            let agent_clone = agent.clone();
            agent.spawn_task(async move {
                let _ = services::agent::set_permission_mode(&agent_clone, &mode).await;
            });
        }
        if let Some(sel) = read_prompt_selection(prefs, Some(session_id)) {
            if services::prompts::is_prompt_selection_valid(agent, &sel) {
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
                clear_stale_prompt_selection(prefs, Some(session_id));
            }
        } else {
            let _ = PromptSelection::Default;
        }
    }

    /// 在发送重新生成的回合前先乐观回退 UI 回合与挂起门状态，避免迟到 `TurnRewound` 误截断新回合。
    pub(crate) fn apply_optimistic_rewind(&mut self, to_turn_id: &str) {
        if crate::stores::turns::rewind_turns(&mut self.state.current.turns, Some(to_turn_id)) {
            self.state.current.plan_draft = None;
            crate::stores::reducer::clear_turn_pending_interactions(&mut self.state);
        }
    }

    pub(crate) fn pending_interaction_count(&self) -> usize {
        active_pending_interaction_count(&self.state, self.background.total_pending_count())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_submission_with_options(
        &mut self,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        sync_prefs_even_if_bound: bool,
        pre_submit_goal: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let can_bind = agent.model_registry_ready() || agent.is_install_started();
        let had_session = self.state.current.loaded_session_id.is_some();
        let is_unbound_remote = !had_session
            && agent.is_foreground_remote()
            && agent.foreground_remote_session().is_none();
        let force_perm_sync = std::mem::take(&mut self.pending_permission_sync);
        let read_prefs = (!had_session && can_bind) || sync_prefs_even_if_bound || force_perm_sync;
        let pref_sid = self.state.current.loaded_session_id.as_deref();
        let snap = read_submit_policy_snapshot(cx, pref_sid, read_prefs);
        let approval_policy = snap.approval_policy;
        let pending_perm_mode = snap.permission_mode;
        let pending_prompt_sel = snap.prompt_selection;

        let resolved_ws = match workspace.as_deref().map(str::trim) {
            Some("") => Some(String::new()),
            Some(ws) => Some(ws.to_string()),
            None => agent
                .foreground_remote_workspace()
                .map(|(_, cwd)| cwd)
                .or_else(|| agent.active_workspace().map(|p| p.display().to_string())),
        };
        let created_sid = if !had_session && can_bind && !is_unbound_remote {
            let new_sid = services::sessions::create_session();
            self.state.current.loaded_session_id = Some(new_sid.clone());
            self.state.current.started_at = Some(chrono::Utc::now());
            self.state.current.workspace = resolved_ws;
            self.state.current.session_list_synced = false;
            if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                promote_new_session_prefs(prefs, &new_sid);
                prefs.write_draft(NEW_SESSION_DRAFT_KEY, "");
            }
            Some(new_sid)
        } else {
            if is_unbound_remote && self.state.current.remote_host.is_none() {
                self.state.current.remote_host =
                    agent.foreground_remote_workspace().map(|(h, _)| h);
            }
            if self.state.current.started_at.is_none() {
                self.state.current.started_at = Some(chrono::Utc::now());
            }
            if self.state.current.workspace.is_none() {
                self.state.current.workspace = resolved_ws;
            }
            None
        };
        let target_sid = self.state.current.loaded_session_id.clone();

        let sub_id = uuid::Uuid::new_v4().to_string();
        let attachments = user_attachments_from_items(&items);
        if !attachments.is_empty() {
            append_item(
                &mut self.state.current.turns,
                &sub_id,
                TurnItem::UserAttachments { attachments },
            );
        }
        if !preview.trim().is_empty() {
            append_item(
                &mut self.state.current.turns,
                &sub_id,
                TurnItem::UserText { text: preview },
            );
        }
        self.active_turn_started_at = Some((sub_id.clone(), Instant::now()));

        let submission = Submission {
            id: sub_id.clone(),
            op: Op::UserInput {
                items,
                thread_settings: ThreadSettingsOverrides {
                    approval_policy: Some(approval_policy),
                    ..ThreadSettingsOverrides::default()
                },
            },
            client_user_message_id: None,
            trace: None,
            workspace,
            source_command,
        };
        self.spawn_ensure_and_submit(
            agent,
            sub_id,
            created_sid,
            target_sid,
            pending_perm_mode,
            pending_prompt_sel,
            sync_prefs_even_if_bound,
            pre_submit_goal,
            submission,
            cx,
        );
        cx.notify();
    }

    /// 异步完成启动等待、必要的新会话重绑以及 `Op::UserInput` 投递；失败时回写错误与提示，避免静默卡死。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_ensure_and_submit(
        &self,
        agent: MinimalAgent,
        sub_id: String,
        created_sid: Option<String>,
        target_sid: Option<String>,
        pending_perm_mode: Option<String>,
        pending_prompt_sel: Option<PromptSelection>,
        sync_prefs_even_if_bound: bool,
        pre_submit_goal: Option<String>,
        submission: Submission,
        cx: &mut Context<Self>,
    ) {
        let had_goal = pre_submit_goal.is_some();
        let spec = services::agent::PreparedTurnSpec {
            target_session_id: target_sid,
            permission_mode: pending_perm_mode,
            prompt_selection: pending_prompt_sel,
            sync_prefs_even_if_bound,
            pre_submit_goal,
            submission,
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            agent.clone().spawn_task(async move {
                if let Err(err) = services::agent::prepare_and_submit_turn(&agent, spec).await {
                    tracing::error!(error = %err.msg, "提交用户消息到 Agent 失败");
                }
            });
            return;
        };

        cx.spawn(async move |weak, cx| {
            let agent_for_promote = host.agent.clone();
            let res = host
                .spawn_transition(async move {
                    services::agent::prepare_and_submit_turn_with_result(&agent, spec)
                        .await
                        .map_err(|e| e.msg)
                })
                .await;

            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(turn_res)) => {
                    if had_goal {
                        this.state.current.goal_active = true;
                        this.state.current.recoverable_goal = None;
                    }
                    if let Some(sid) = created_sid
                        && this.state.current.loaded_session_id.as_deref() == Some(sid.as_str())
                    {
                        NavController::open_session(sid, cx);
                        NavController::trigger_session_refresh(cx);
                    } else if let Some(remote_sid) = turn_res.bound_session_id
                        && this.state.current.loaded_session_id.is_none()
                    {
                        this.promote_pending_remote_session(
                            remote_sid,
                            turn_res.remote_host,
                            turn_res.remote_cwd,
                            &sub_id,
                            &agent_for_promote,
                            cx,
                        );
                    } else if had_goal {
                        NavController::trigger_session_refresh(cx);
                    }
                    cx.notify();
                }
                Ok(Err(msg)) => {
                    tracing::error!(error = %msg, "提交用户消息到 Agent 失败");
                    this.fail_submission_dispatch(&sub_id, created_sid.as_deref(), msg, cx);
                }
                Err(join_err) => {
                    let msg = format!("提交任务异常终止: {join_err}");
                    tracing::error!(error = %msg, "提交用户消息任务 panic/取消");
                    this.fail_submission_dispatch(&sub_id, created_sid.as_deref(), msg, cx);
                }
            });
        })
        .detach();
    }

    /// 在未绑定活跃远程工作区首条消息 SSH 懒建连成功后，原子接管远端生成的会话 ID 与早期事件。
    fn promote_pending_remote_session(
        &mut self,
        session_id: String,
        remote_host: Option<String>,
        remote_cwd: Option<String>,
        sub_id: &str,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.binding_target_sid = None;
        self.state.current.loaded_session_id = Some(session_id.clone());
        if self.state.current.started_at.is_none() {
            self.state.current.started_at = Some(chrono::Utc::now());
        }
        if let Some(h) = remote_host.or_else(|| agent.foreground_remote_workspace().map(|(h, _)| h))
        {
            self.state.current.remote_host = Some(h);
        }
        if let Some(cwd) =
            remote_cwd.or_else(|| agent.foreground_remote_workspace().map(|(_, w)| w))
        {
            self.state.current.workspace = Some(cwd);
        }
        if let Some(bg) = self.background.take(&session_id) {
            for bg_turn in &bg.turns {
                if let Some(cur_turn) = self
                    .state
                    .current
                    .turns
                    .iter_mut()
                    .find(|t| t.id == bg_turn.id)
                {
                    for item in &bg_turn.items {
                        let skip_dup = matches!(
                            item,
                            TurnItem::UserText { .. } | TurnItem::UserAttachments { .. }
                        ) && cur_turn.items.iter().any(|existing| {
                            matches!(
                                (existing, item),
                                (TurnItem::UserText { .. }, TurnItem::UserText { .. })
                                    | (
                                        TurnItem::UserAttachments { .. },
                                        TurnItem::UserAttachments { .. }
                                    )
                            )
                        });
                        if !skip_dup {
                            cur_turn.items.push(item.clone());
                        }
                    }
                    cur_turn.status = bg_turn.status;
                    if bg_turn.tokens.is_some() {
                        cur_turn.tokens = bg_turn.tokens.clone();
                    }
                    if bg_turn.duration_ms.is_some() {
                        cur_turn.duration_ms = bg_turn.duration_ms;
                    }
                    if bg_turn.completed_at.is_some() {
                        cur_turn.completed_at = bg_turn.completed_at;
                    }
                    if bg_turn.rollout_id.is_some() {
                        cur_turn.rollout_id = bg_turn.rollout_id.clone();
                    }
                } else {
                    self.state.current.turns.push(bg_turn.clone());
                }
            }
            self.state.current.promote_background(bg);
        }
        if self.active_turn_started_at.is_none() {
            self.active_turn_started_at = Some((sub_id.to_string(), Instant::now()));
        }
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            promote_new_session_prefs(prefs, &session_id);
            prefs.write_draft(NEW_SESSION_DRAFT_KEY, "");
        }
        NavController::open_session(session_id, cx);
        NavController::notify_workspace_changed(cx);
        NavController::trigger_session_refresh(cx);
    }

    fn fail_submission_dispatch(
        &mut self,
        sub_id: &str,
        clear_created_sid: Option<&str>,
        msg: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(created) = clear_created_sid
            && self.state.current.loaded_session_id.as_deref() == Some(created)
        {
            self.state.current.loaded_session_id = None;
        }
        mark_turn(
            &mut self.state.current.turns,
            sub_id,
            TurnRunStatus::Aborted,
            None,
            None,
        );
        append_item(
            &mut self.state.current.turns,
            sub_id,
            TurnItem::Error {
                code: "SUBMIT_ERROR".to_string(),
                message: msg.clone(),
            },
        );
        self.state.current.last_error = Some(msg.clone());
        push_toast(&mut self.state, ToastKind::Error, msg);
        cx.notify();
    }
}
