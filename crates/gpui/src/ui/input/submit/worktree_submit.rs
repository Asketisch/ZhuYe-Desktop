//! 勾选 Worktree 时延迟发起任务的异步创建与会话绑定流。

use gpui_kit::{Context, Window};
use zhuye_desktop_host::error::HostError;
use zhuye_desktop_host::services;
use zhuye_protocol::{PromptAction, ThreadId, UserInputItem};

use crate::app::HostRuntime;
use crate::stores::policy::write_permission_preference;
use crate::stores::session_effects::{
    RewindResubmitRequest, read_submit_policy_snapshot, rewind_and_resubmit,
};
use crate::stores::types::{ToastKind, WorktreeIntent};
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::input::composer::ComposerView;
use crate::ui::nav::NavController;
use crate::ui::primitives::tr_vars;

impl ComposerView {
    /// 先创建 git worktree 并切换到工作树目录（必要时建新会话绑定），成功后再发起首轮任务。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_after_worktree(
        &mut self,
        trimmed: String,
        items: Vec<UserInputItem>,
        source_cmd: Option<String>,
        enter_plan_mode: bool,
        goal_arg: Option<String>,
        worktree_intent: Option<WorktreeIntent>,
        submit_draft_key: String,
        host: HostRuntime,
        store_h: AgentStoreHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.worktree_creating = true;
        cx.notify();

        let snap = read_submit_policy_snapshot(cx, None, true);
        let approval_policy = snap.approval_policy;
        let pending_prompt_sel = snap.prompt_selection;
        let pending_perm_mode = snap.permission_mode;
        let branch_ref = match worktree_intent {
            Some(WorktreeIntent::Branch(b)) => Some(b),
            _ => None,
        };
        let wt_name = format!("zhuye-{}", crate::stores::types::now_ms());
        let agent = host.agent.clone();

        cx.spawn_in(window, async move |weak, cx| {
            let wt_name_bg = wt_name.clone();
            let res = host
                .spawn_transition(async move {
                    let wt = services::git::create_worktree_async(
                        &agent,
                        &wt_name_bg,
                        branch_ref.as_deref(),
                        None,
                    )
                    .await?;
                    let bound_sid = if let Some((rhost, _)) = agent.foreground_remote_workspace() {
                        if let Some(rsid) = agent.foreground_remote_session() {
                            services::connect::remote_switch_cwd(&agent, &rsid, wt.path.clone())
                                .await?;
                            Some(rsid)
                        } else {
                            services::workspaces::set_remote_workspace(
                                &agent,
                                rhost,
                                wt.path.clone(),
                                Some(true),
                            )
                            .await?;
                            None
                        }
                    } else {
                        services::workspaces::set_workspace(&agent, wt.path.clone(), Some(true))
                            .await?;
                        let effective_perm_mode = if enter_plan_mode {
                            Some("plan".to_string())
                        } else {
                            pending_perm_mode
                        };
                        if agent.model_registry_ready() {
                            let new_sid = services::sessions::create_session();
                            let tid = ThreadId::parse_str(&new_sid)
                                .map_err(|e| HostError { msg: e.to_string() })?;
                            if approval_policy == zhuye_protocol::ApprovalPolicy::FullAccess {
                                let _ = services::connect::ensure_full_access_network(&agent).await;
                            }
                            let _ = services::agent::set_approval_policy(
                                &agent,
                                Some(tid),
                                approval_policy,
                            )
                            .await;
                            services::sessions::bind_session(&agent, tid).await?;
                            if let Some(mode) = effective_perm_mode {
                                let _ = services::agent::set_permission_mode(&agent, &mode).await;
                            }
                            if let Some(sel) = pending_prompt_sel
                                && services::prompts::is_prompt_selection_valid(&agent, &sel)
                            {
                                let _ = services::prompts::prompt_command(
                                    &agent,
                                    PromptAction::Select {
                                        selection: Some(sel),
                                    },
                                )
                                .await;
                            }
                            Some(new_sid)
                        } else {
                            None
                        }
                    };
                    Ok::<_, HostError>((wt, bound_sid))
                })
                .await;

            let _ = cx.update(|window, cx| {
                let err_msg = match res {
                    Ok(Ok((wt, bound_sid))) => {
                        let display_name = if wt.branch.is_empty() {
                            wt_name.clone()
                        } else {
                            wt.branch.clone()
                        };
                        let toast_msg =
                            tr_vars("composer.worktree.created", &[("name", display_name)], cx);
                        if enter_plan_mode && let Some(prefs) = cx.try_global::<PreferencesStore>()
                        {
                            write_permission_preference(prefs, bound_sid.as_deref(), "plan");
                        }
                        store_h.0.update(cx, |store, cx| {
                            store.apply_worktree_created(bound_sid.clone(), toast_msg, cx);
                            if enter_plan_mode {
                                store.set_permission_mode("plan", false, cx);
                            }
                            store.submit_configured(
                                trimmed.clone(),
                                items,
                                Some(wt.path.clone()),
                                source_cmd,
                                enter_plan_mode,
                                goal_arg,
                                host.agent.clone(),
                                cx,
                            );
                        });
                        if let Some(sid) = bound_sid {
                            NavController::open_session(sid, cx);
                        }
                        let _ = weak.update(cx, |this, cx| {
                            this.worktree_creating = false;
                            this.attachments.clear();
                            this.edit_rewind_turn = None;
                            this.clear_after_send_for(&submit_draft_key, window, cx);
                            this.pickers.update(cx, |p, cx| p.refresh_all(cx));
                        });
                        NavController::trigger_session_refresh(cx);
                        return;
                    }
                    Ok(Err(e)) => e.msg,
                    Err(e) => e.to_string(),
                };

                let toast_msg = tr_vars("composer.worktree.createFailed", &[("msg", err_msg)], cx);
                store_h.0.update(cx, |store, cx| {
                    store.push_toast(ToastKind::Error, toast_msg, cx);
                });
                let _ = weak.update(cx, |this, cx| {
                    this.worktree_creating = false;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// 编辑历史消息后重新发送：先阻塞等待后端 `Op::Rewind` 完成截断并刷新内存，再同步回退 UI 回合并按原/新模式投递。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit_edited_turn_after_rewind(
        &self,
        rewind_id: String,
        was_running: bool,
        preview: String,
        items: Vec<UserInputItem>,
        workspace: Option<String>,
        source_command: Option<String>,
        plan_task: bool,
        goal_arg: Option<String>,
        cx: &mut Context<Self>,
    ) {
        rewind_and_resubmit(
            RewindResubmitRequest {
                rewind_id,
                was_running,
                preview,
                items,
                workspace,
                source_command,
                plan_task,
                goal_arg,
            },
            cx,
        );
    }
}
