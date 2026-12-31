//! AgentStore 的交互回执响应、转向提交与新会话偏好同步动作。

use std::time::Instant;

use gpui_kit::{App, Context};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::event_msg::McpElicitationResponse;
use zhuye_protocol::{
    AskUserAnswer, Op, PlanApprovalChoice, PromptSelection, ReviewDecision, Submission,
    ThreadSettingsOverrides, UserInputItem,
};

use super::agent_store::AgentStore;
use crate::app::HostRuntime;
use crate::stores::notify::active_pending_interaction_count;
use crate::stores::policy::promote_new_session_prefs;
use crate::stores::preferences::{NEW_SESSION_DRAFT_KEY, PreferencesStore};
use crate::stores::reducer::push_toast;
use crate::stores::session_effects::{pin_created_session_defaults, read_submit_policy_snapshot};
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
        let snapshot = self
            .state
            .current
            .pending_approvals
            .iter()
            .find(|a| a.id == id)
            .cloned();
        let target_sid = self.state.current.loaded_session_id.clone();
        self.state.current.pending_approvals.retain(|a| a.id != id);
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let id_bg = id.clone();
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        if is_hook {
                            services::agent::hook_approval(&agent, id_bg, decision).await
                        } else {
                            services::agent::tool_approval(&agent, id_bg, decision).await
                        }
                    })
                    .await;
                let err_msg = match res {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e.msg,
                    Err(je) => format!("审批回执任务异常终止: {je}"),
                };
                tracing::error!(error = %err_msg, "发送审批回执失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && !store
                            .state
                            .current
                            .pending_approvals
                            .iter()
                            .any(|a| a.id == item.id)
                    {
                        store.state.current.pending_approvals.push(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("发送审批回执失败：{err_msg}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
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
        }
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
        let snapshot = self
            .state
            .current
            .pending_questions
            .iter()
            .find(|q| q.id == id)
            .cloned();
        let target_sid = self.state.current.loaded_session_id.clone();
        self.state.current.pending_questions.retain(|q| q.id != id);
        crate::stores::turns_question::apply_optimistic_question_response(
            &mut self.state.current.turns,
            &id,
            &answers,
        );
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        services::agent::ask_user_question_response_typed(&agent, id, answers).await
                    })
                    .await;
                let err_msg = match res {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e.msg,
                    Err(je) => format!("回答回执任务异常终止: {je}"),
                };
                tracing::error!(error = %err_msg, "发送问题回答失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && !store
                            .state
                            .current
                            .pending_questions
                            .iter()
                            .any(|q| q.id == item.id)
                    {
                        store.state.current.pending_questions.push(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("发送问题回答失败：{err_msg}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
            agent.clone().spawn_task(async move {
                if let Err(err) =
                    services::agent::ask_user_question_response_typed(&agent, id, answers).await
                {
                    tracing::error!(error = %err, "发送问题回答失败");
                }
            });
        }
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
        let snapshot = self
            .state
            .current
            .pending_ask_user
            .iter()
            .find(|u| u.id == id)
            .cloned();
        let target_sid = self.state.current.loaded_session_id.clone();
        self.state.current.pending_ask_user.retain(|u| u.id != id);
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        services::agent::ask_user_input_response(&agent, id, text).await
                    })
                    .await;
                let err_msg = match res {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e.msg,
                    Err(je) => format!("询问回执任务异常终止: {je}"),
                };
                tracing::error!(error = %err_msg, "发送自由文本回答失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && !store
                            .state
                            .current
                            .pending_ask_user
                            .iter()
                            .any(|u| u.id == item.id)
                    {
                        store.state.current.pending_ask_user.push(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("发送回答失败：{err_msg}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
            agent.clone().spawn_task(async move {
                if let Err(err) = services::agent::ask_user_input_response(&agent, id, text).await {
                    tracing::error!(error = %err, "发送自由文本回答失败");
                }
            });
        }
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
        let snapshot = self.state.current.pending_plan.take();
        let target_sid = self.state.current.loaded_session_id.clone();
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        services::agent::plan_approval(&agent, id, choice).await
                    })
                    .await;
                let err_msg = match res {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e.msg,
                    Err(je) => format!("计划审批任务异常终止: {je}"),
                };
                tracing::error!(error = %err_msg, "发送计划审批回执失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && store.state.current.pending_plan.is_none()
                    {
                        store.state.current.pending_plan = Some(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("计划审批发送失败：{err_msg}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let err = match services::agent::plan_approval(&agent, id, choice).await {
                    Ok(_) => return,
                    Err(e) => e.msg,
                };
                tracing::error!(error = %err, "发送计划审批回执失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && store.state.current.pending_plan.is_none()
                    {
                        store.state.current.pending_plan = Some(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("计划审批发送失败：{err}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// 应答 MCP Elicitation 表单/URL 请求。
    pub fn respond_elicitation(
        &mut self,
        response: McpElicitationResponse,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self
            .state
            .current
            .pending_elicitations
            .iter()
            .find(|e| e.id == response.id)
            .cloned();
        let target_sid = self.state.current.loaded_session_id.clone();
        self.state
            .current
            .pending_elicitations
            .retain(|e| e.id != response.id);
        if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                let res = host
                    .spawn_agent(|agent| async move {
                        services::agent::mcp_elicitation_response(
                            &agent,
                            response.id,
                            response.action,
                            response.content,
                        )
                        .await
                    })
                    .await;
                let err_msg = match res {
                    Ok(Ok(_)) => return,
                    Ok(Err(e)) => e.msg,
                    Err(je) => format!("MCP 征询回执任务异常终止: {je}"),
                };
                tracing::error!(error = %err_msg, "发送 MCP 征询回执失败");
                let _ = weak.update(cx, |store, cx| {
                    if let Some(item) = snapshot
                        && store.state.current.loaded_session_id == target_sid
                        && !store
                            .state
                            .current
                            .pending_elicitations
                            .iter()
                            .any(|e| e.id == item.id)
                    {
                        store.state.current.pending_elicitations.push(item);
                    }
                    push_toast(
                        &mut store.state,
                        ToastKind::Error,
                        format!("MCP 征询回执失败：{err_msg}"),
                    );
                    cx.notify();
                });
            })
            .detach();
        } else {
            agent.clone().spawn_task(async move {
                if let Err(err) = services::agent::mcp_elicitation_response(
                    &agent,
                    response.id,
                    response.action,
                    response.content,
                )
                .await
                {
                    tracing::error!(error = %err, "发送 MCP 征询回执失败");
                }
            });
        }
        cx.notify();
    }

    /// 新会话 ID 落定或历史会话绑定后同步审批策略、工作模式、提示词与思考强度。
    pub fn sync_new_session_policies(
        &mut self,
        session_id: &str,
        has_records: bool,
        agent: &MinimalAgent,
        cx: &App,
    ) {
        if let Some(effort) = crate::stores::session_effects::sync_bound_session_policies(
            session_id,
            has_records,
            &self.state.current.permission_mode,
            agent,
            cx,
        ) {
            if let Some(session) = self.state.current.session.as_mut() {
                session.effort = Some(effort);
            } else {
                self.state.current.session = Some(crate::stores::types::SessionConfigMirror {
                    session_id: session_id.to_string(),
                    model: String::new(),
                    provider: String::new(),
                    effort: Some(effort),
                });
            }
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
            // 修复原因/依据：直接切换 loaded_session_id 必须重置序号跟踪器，防止沿用旧会话或滞后标记。
            self.seq_tracker.reset();
            self.state.current.loaded_session_id = Some(new_sid.clone());
            self.state.current.started_at = Some(chrono::Utc::now());
            self.state.current.workspace = resolved_ws;
            self.state.current.session_list_synced = false;
            if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                pin_created_session_defaults(prefs, &new_sid, &agent);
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

        let start_ws_gen = self.pending_workspace_gen;
        let expected_sid = self.state.current.loaded_session_id.clone();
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
                        && this.binding_target_sid.is_none()
                        && this.pending_workspace_gen == start_ws_gen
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
                    this.fail_submission_dispatch(
                        &sub_id,
                        created_sid.as_deref(),
                        expected_sid.as_deref(),
                        msg,
                        cx,
                    );
                }
                Err(join_err) => {
                    let msg = format!("提交任务异常终止: {join_err}");
                    tracing::error!(error = %msg, "提交用户消息任务 panic/取消");
                    this.fail_submission_dispatch(
                        &sub_id,
                        created_sid.as_deref(),
                        expected_sid.as_deref(),
                        msg,
                        cx,
                    );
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
        // 修复原因/依据：远程首条消息转正会话 ID 时重置 seq_tracker，防止继承空窗口滞后状态。
        self.seq_tracker.reset();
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
                        // 按内容而非仅按枚举变体去重，防止建连期发送的第二条用户消息被误丢。
                        let skip_dup = match item {
                            TurnItem::UserText { text } => cur_turn.items.iter().any(|existing| {
                                matches!(existing, TurnItem::UserText { text: et } if et == text)
                            }),
                            TurnItem::UserAttachments { attachments } => {
                                cur_turn.items.iter().any(|existing| {
                                    matches!(existing, TurnItem::UserAttachments { attachments: ea } if ea == attachments)
                                })
                            }
                            _ => false,
                        };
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
        expected_sid: Option<&str>,
        msg: String,
        cx: &mut Context<Self>,
    ) {
        let cur_sid = self.state.current.loaded_session_id.as_deref();
        let belongs_to_current = match clear_created_sid {
            Some(created) => cur_sid == Some(created),
            None => cur_sid == expected_sid,
        };
        if let Some(created) = clear_created_sid
            && cur_sid == Some(created)
        {
            self.state.current.loaded_session_id = None;
        }
        // 修复原因/依据：提交失败回调到达时若用户已切换会话，仅弹 Toast 不得污染新会话的 Turn 与 last_error。
        if belongs_to_current {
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
        }
        push_toast(&mut self.state, ToastKind::Error, msg);
        cx.notify();
    }
}
