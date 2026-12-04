//! 勾选 Worktree 时延迟发起任务的异步创建与会话绑定流。

use gpui_kit::Context;
use zhuye_desktop_host::error::HostError;
use zhuye_desktop_host::services;
use zhuye_protocol::{PromptAction, ThreadId, UserInputItem};

use crate::app::HostRuntime;
use crate::stores::policy::{
    promote_new_session_prefs, read_permission_preference, read_prompt_selection,
};
use crate::stores::reducer::push_toast;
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
        worktree_intent: Option<WorktreeIntent>,
        host: HostRuntime,
        store_h: AgentStoreHandle,
        cx: &mut Context<Self>,
    ) {
        self.worktree_creating = true;
        cx.notify();

        let (pending_prompt_sel, pending_perm_mode) = cx
            .try_global::<PreferencesStore>()
            .map(|prefs| {
                (
                    read_prompt_selection(prefs, None),
                    read_permission_preference(prefs, None),
                )
            })
            .unwrap_or((None, None));
        let branch_ref = match worktree_intent {
            Some(WorktreeIntent::Branch(b)) => Some(b),
            _ => None,
        };
        let wt_name = format!("zhuye-{}", crate::stores::types::now_ms());
        let agent = host.agent.clone();
        let rt = host.tokio.clone();

        cx.spawn(async move |weak, cx| {
            let wt_name_bg = wt_name.clone();
            let res = rt
                .spawn(async move {
                    let wt =
                        services::git::create_worktree(&wt_name_bg, branch_ref.as_deref(), None)?;
                    services::workspaces::set_workspace(&agent, wt.path.clone(), Some(true))
                        .await?;
                    let bound_sid = if agent.model_registry_ready() {
                        let new_sid = services::sessions::create_session();
                        let tid = ThreadId::parse_str(&new_sid)
                            .map_err(|e| HostError { msg: e.to_string() })?;
                        services::sessions::bind_session(&agent, tid).await?;
                        if let Some(mode) = pending_perm_mode {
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
                    };
                    Ok::<_, HostError>((wt, bound_sid))
                })
                .await;

            cx.update(|cx| {
                let err_msg = match res {
                    Ok(Ok((wt, bound_sid))) => {
                        let display_name = if wt.branch.is_empty() {
                            wt_name.clone()
                        } else {
                            wt.branch.clone()
                        };
                        let toast_msg =
                            tr_vars("composer.worktree.created", &[("name", display_name)], cx);
                        store_h.0.update(cx, |store, cx| {
                            store.state.worktree_intent = None;
                            push_toast(&mut store.state, ToastKind::Info, toast_msg);
                            if let Some(ref sid) = bound_sid {
                                store.state.loaded_session_id = Some(sid.clone());
                                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                                    promote_new_session_prefs(prefs, sid);
                                }
                            }
                            if source_cmd
                                .as_deref()
                                .is_some_and(|s| s.starts_with("/goal "))
                            {
                                store.submit_goal_task(
                                    trimmed.clone(),
                                    items,
                                    Some(wt.path.clone()),
                                    source_cmd,
                                    host.agent.clone(),
                                    cx,
                                );
                            } else {
                                store.submit_user_input(
                                    trimmed.clone(),
                                    items,
                                    Some(wt.path.clone()),
                                    source_cmd,
                                    host.agent.clone(),
                                    cx,
                                );
                            }
                        });
                        if let Some(sid) = bound_sid {
                            NavController::open_session(sid, cx);
                        }
                        let _ = weak.update(cx, |this, cx| {
                            this.worktree_creating = false;
                            this.attachments.clear();
                            this.edit_rewind_turn = None;
                            this.history.push(trimmed);
                            this.pending_clear_after_send = true;
                            this.persist_draft("", cx);
                            this.pickers.update(cx, |p, cx| p.refresh_all(cx));
                            cx.notify();
                        });
                        NavController::trigger_session_refresh(cx);
                        return;
                    }
                    Ok(Err(e)) => e.msg,
                    Err(e) => e.to_string(),
                };

                let toast_msg = tr_vars("composer.worktree.createFailed", &[("msg", err_msg)], cx);
                store_h.0.update(cx, |store, cx| {
                    push_toast(&mut store.state, ToastKind::Error, toast_msg);
                    cx.notify();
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
        host: HostRuntime,
        store_h: AgentStoreHandle,
        cx: &mut Context<Self>,
    ) {
        let target_sid = store_h.0.read(cx).state.loaded_session_id.clone();
        let agent = host.agent.clone();
        let rt = host.tokio.clone();
        let agent_for_store = host.agent.clone();

        cx.spawn(async move |_, cx| {
            let rewind_bg = rewind_id.clone();
            let res = rt
                .spawn(async move {
                    if let Some(sid_str) = target_sid.as_deref()
                        && let Ok(tid) = ThreadId::parse_str(sid_str)
                        && agent.model_registry_ready()
                        && agent.bound_session_id() != Some(tid)
                    {
                        services::sessions::bind_session(&agent, tid).await?;
                    }
                    if was_running {
                        let _ = services::agent::interrupt(&agent, None).await;
                    }
                    services::agent::rewind(&agent, Some(rewind_bg)).await
                })
                .await;

            match res {
                Ok(Ok(_)) => {
                    store_h.0.update(cx, |store, cx| {
                        store.apply_optimistic_rewind(&rewind_id);
                        store.submit_configured(
                            preview,
                            items,
                            workspace,
                            source_command,
                            plan_task,
                            goal_arg,
                            agent_for_store,
                            cx,
                        );
                    });
                }
                Ok(Err(err)) => {
                    tracing::error!(error = %err.msg, "编辑历史消息回退失败");
                    store_h.0.update(cx, |store, cx| {
                        push_toast(&mut store.state, ToastKind::Error, err.msg);
                        cx.notify();
                    });
                }
                Err(join_err) => {
                    let msg = format!("编辑回退任务异常终止: {join_err}");
                    tracing::error!(error = %msg);
                    store_h.0.update(cx, |store, cx| {
                        push_toast(&mut store.state, ToastKind::Error, msg);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}
