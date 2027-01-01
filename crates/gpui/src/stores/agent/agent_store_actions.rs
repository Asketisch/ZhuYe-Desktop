//! `AgentStore` 对外语义写操作收口（消除视图层对 `AgentState` 字段的直接写入）。

use gpui_kit::Context;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::PromptSelection;

use crate::stores::agent_store::AgentStore;
use crate::stores::policy::promote_new_session_prefs;
use crate::stores::preferences::{NEW_SESSION_DRAFT_KEY, PreferencesStore};
use crate::stores::queue::remove_queued_message as queue_remove;
use crate::stores::reducer::push_toast;
use crate::stores::types::{PromptState, ToastKind, WorktreeIntent};

pub(crate) type SteerErrorCallback =
    Box<dyn FnOnce(&mut AgentStore, &str, &mut Context<AgentStore>) + 'static>;

impl AgentStore {
    /// 推入一条全局轻提示并触发 UI 刷新。
    pub fn push_toast(&mut self, kind: ToastKind, message: String, cx: &mut Context<Self>) {
        push_toast(&mut self.state, kind, message);
        cx.notify();
    }

    /// 关闭指定 ID 的全局轻提示（若存在则刷新 UI）。
    pub fn dismiss_toast(&mut self, id: &str, cx: &mut Context<Self>) {
        let before = self.state.toasts.len();
        self.state.toasts.retain(|t| t.id != id);
        if self.state.toasts.len() != before {
            cx.notify();
        }
    }

    /// 关闭当前展示的模型组 Failover 通知横幅。
    pub fn dismiss_plan_failover(&mut self, cx: &mut Context<Self>) {
        if self.state.plan_failover.take().is_some() {
            cx.notify();
        }
    }

    /// 更新当前会话权限模式标记，并可选同步标记首次提交需下发偏好到宿主机。
    pub fn set_permission_mode(
        &mut self,
        mode: impl Into<String>,
        pending_sync: bool,
        cx: &mut Context<Self>,
    ) {
        self.state.current.permission_mode = mode.into();
        if pending_sync {
            self.pending_permission_sync = true;
        }
        cx.notify();
    }

    /// 同步提示词选择与可选 Plan 模式切换（Prompt 选择器提交专用）。
    pub fn update_prompt_selection(
        &mut self,
        selection: PromptSelection,
        profile: String,
        fallback: PromptState,
        switch_to_plan: bool,
        cx: &mut Context<Self>,
    ) {
        let updated = match self.state.prompt.take() {
            Some(mut prev) => {
                prev.selection = selection;
                prev.profile = profile;
                prev.fallback_reason = None;
                prev
            }
            None => fallback,
        };
        self.state.prompt = Some(updated);
        if switch_to_plan {
            self.state.current.permission_mode = "plan".to_string();
        }
        cx.notify();
    }

    /// 更新当前会话 Goal 模式激活状态，并在退出时清理快照与续跑等待态。
    pub fn set_goal_active(&mut self, active: bool, clear_snapshot: bool, cx: &mut Context<Self>) {
        self.state.current.goal_active = active;
        if active {
            self.state.current.recoverable_goal = None;
        } else {
            self.state.current.awaiting_continuation = false;
        }
        if clear_snapshot {
            self.goal_snapshot = None;
        }
        cx.notify();
    }

    /// 手动退出 Goal 模式后清零 Goal 状态并立即尝试排空队列（决策 2）。
    pub fn complete_goal_exit(&mut self, agent: &MinimalAgent, cx: &mut Context<Self>) {
        self.state.current.goal_active = false;
        self.state.current.awaiting_continuation = false;
        self.state.current.recoverable_goal = None;
        self.goal_snapshot = None;
        self.try_drain_queued_message(agent, cx);
        cx.notify();
    }

    /// 显式放弃可恢复 Goal 断点后立即尝试排空队列（决策 2）。
    pub fn clear_recoverable_goal_and_drain(
        &mut self,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.state.current.recoverable_goal = None;
        self.try_drain_queued_message(agent, cx);
        cx.notify();
    }

    /// 立即向已挂载但处于空闲/暂停态的 Goal 发送继续执行提示（绕过等待期自动入队）。
    pub fn continue_mounted_goal(
        &mut self,
        prompt: String,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let items = vec![zhuye_protocol::UserInputItem::Text {
            text: prompt.clone(),
        }];
        self.dispatch_submission_now(prompt, items, None, None, agent, cx);
    }

    /// 从宿主机实时同步活跃 Goal 快照与磁盘可恢复侧车（切模型、热重绑或恢复/放弃后调用）。
    pub fn refresh_goal_from_host(&mut self, agent: &MinimalAgent, cx: &mut Context<Self>) {
        self.sync_goal_snapshot_for_window(agent, true);
        cx.notify();
    }

    /// 直接更新前端持有的未挂载 Goal 可恢复断点记录（例如放弃恢复时立即隐藏引导横幅）。
    pub fn set_recoverable_goal(
        &mut self,
        rec: Option<zhuye_desktop_host::services::sessions::PersistedGoalRecord>,
        cx: &mut Context<Self>,
    ) {
        self.state.current.recoverable_goal = rec;
        cx.notify();
    }

    /// 同步当前会话镜像中的推理强度档位（供菜单栏循环切换推理强度后即时对齐前端展示）。
    pub fn sync_session_effort(
        &mut self,
        effort: zhuye_protocol::ReasoningEffortMirror,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.state.current.session.as_mut() {
            session.effort = Some(effort);
        } else {
            self.state.current.session = Some(crate::stores::types::SessionConfigMirror {
                session_id: String::new(),
                model: String::new(),
                provider: String::new(),
                effort: Some(effort),
            });
        }
        cx.notify();
    }

    /// 清除状态栏/检查器展示的最近会话级错误。
    pub fn clear_last_error(&mut self, cx: &mut Context<Self>) {
        if self.state.current.last_error.take().is_some() {
            cx.notify();
        }
    }

    /// 设置或清除新会话首条提交前的隔离 worktree 意图。
    pub fn set_worktree_intent(&mut self, intent: Option<WorktreeIntent>, cx: &mut Context<Self>) {
        self.state.current.worktree_intent = intent;
        cx.notify();
    }

    /// 延迟创建 worktree 成功后同步清理意图、提示用户并转正预分配会话 ID 与偏好。
    pub fn apply_worktree_created(
        &mut self,
        bound_sid: Option<String>,
        toast_msg: String,
        cx: &mut Context<Self>,
    ) {
        self.state.current.worktree_intent = None;
        push_toast(&mut self.state, ToastKind::Info, toast_msg);
        if let Some(sid) = bound_sid {
            let can_adopt = self.binding_target_sid.is_none()
                && (self.state.current.loaded_session_id.is_none()
                    || self.state.current.loaded_session_id.as_deref() == Some(sid.as_str()));
            if can_adopt {
                // 修复原因/依据：转正预分配会话 ID 时重置 seq_tracker 并避免覆盖用户刚切换到的其他会话。
                self.seq_tracker.reset();
                self.state.current.loaded_session_id = Some(sid.clone());
                if let Some(prefs) = cx.try_global::<PreferencesStore>() {
                    promote_new_session_prefs(prefs, &sid);
                    prefs.write_draft(NEW_SESSION_DRAFT_KEY, "");
                }
            }
        }
        cx.notify();
    }

    /// 从发送队列移除一条消息，并可选立即转向（Steer）发送。
    pub fn remove_queued_message(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let removed = queue_remove(&mut self.state, id);
        if removed {
            cx.notify();
        }
        removed
    }

    /// 转向消息（`Op::Steer`）；失败时向用户弹出错误提示，避免消息静默丢失。
    pub fn steer(
        &self,
        items: Vec<zhuye_protocol::UserInputItem>,
        priority: Option<zhuye_protocol::SteeringPriorityMirror>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.steer_with_recovery(items, priority, agent, None, cx);
    }

    pub(crate) fn steer_with_recovery(
        &self,
        items: Vec<zhuye_protocol::UserInputItem>,
        priority: Option<zhuye_protocol::SteeringPriorityMirror>,
        agent: MinimalAgent,
        on_error: Option<SteerErrorCallback>,
        cx: &mut Context<Self>,
    ) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        agent.clone().spawn_task(async move {
            let res = zhuye_desktop_host::services::agent::steer_typed(
                &agent,
                priority.unwrap_or_default(),
                items,
            )
            .await;
            let _ = tx.send(res);
        });
        cx.spawn(async move |weak, cx| {
            let err_msg = match rx.await {
                Ok(Ok(_)) => return,
                Ok(Err(e)) => e.msg,
                Err(_) => "立即注入任务提前中断".to_string(),
            };
            let _ = weak.update(cx, |store, cx| {
                if let Some(cb) = on_error {
                    cb(store, &err_msg, cx);
                } else {
                    store.push_toast(ToastKind::Error, format!("注入消息失败: {err_msg}"), cx);
                }
            });
        })
        .detach();
    }

    /// 从排队列表立即注入消息到当前运行回合（不打断正在执行的工具）；若当前已无运行回合则转为普通提交，防止消息丢失。
    pub fn steer_now_from_queue(
        &mut self,
        id: &str,
        preview: String,
        items: Vec<zhuye_protocol::UserInputItem>,
        workspace: Option<String>,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let orig_entry = self
            .state
            .queued_messages
            .iter()
            .find(|m| m.id == id)
            .cloned();
        if !queue_remove(&mut self.state, id) {
            return;
        }
        if crate::stores::queue::select_is_turn_running(&self.state) {
            let mut optimistic_turn_id = None;
            let mut optimistic_added = 0usize;
            if let Some(turn_id) = self
                .state
                .current
                .turns
                .iter()
                .rev()
                .find(|t| t.status == crate::stores::types::TurnRunStatus::Streaming)
                .or_else(|| self.state.current.turns.last())
                .map(|t| t.id.clone())
            {
                let attachments = crate::stores::turns::user_attachments_from_items(&items);
                if !attachments.is_empty() {
                    crate::stores::turns::append_item(
                        &mut self.state.current.turns,
                        &turn_id,
                        crate::stores::types::TurnItem::UserAttachments { attachments },
                    );
                    optimistic_added += 1;
                }
                if !preview.trim().is_empty() {
                    crate::stores::turns::append_item(
                        &mut self.state.current.turns,
                        &turn_id,
                        crate::stores::types::TurnItem::UserText {
                            text: preview.clone(),
                        },
                    );
                    optimistic_added += 1;
                }
                if optimistic_added > 0 {
                    optimistic_turn_id = Some(turn_id);
                }
            }
            let steer_sid = self.state.current.loaded_session_id.clone();
            let preview_rb = preview.clone();
            let rollback = Box::new(
                move |store: &mut Self, err_msg: &str, cx: &mut Context<Self>| {
                    // 修复原因/依据：Op::Steer 失败时回滚尾部乐观消息并重新入队，且仅在未切会话时动当前 Turn。
                    if store.state.current.loaded_session_id == steer_sid
                        && let Some(ref tid) = optimistic_turn_id
                        && let Some(turn) =
                            store.state.current.turns.iter_mut().find(|t| &t.id == tid)
                    {
                        let mut left = optimistic_added;
                        while left > 0 {
                            let matches_tail = match turn.items.last() {
                                Some(crate::stores::types::TurnItem::UserText { text }) => {
                                    text == &preview_rb
                                }
                                Some(crate::stores::types::TurnItem::UserAttachments {
                                    ..
                                }) => true,
                                _ => false,
                            };
                            if matches_tail {
                                turn.items.pop();
                                left -= 1;
                            } else {
                                break;
                            }
                        }
                    }
                    if let Some(entry) = orig_entry
                        && !store.state.queued_messages.iter().any(|m| m.id == entry.id)
                    {
                        store.state.queued_messages.insert(0, entry);
                    }
                    store.push_toast(
                        ToastKind::Error,
                        format!("立即注入失败，消息已放回队列: {err_msg}"),
                        cx,
                    );
                },
            );
            self.steer_with_recovery(
                items,
                Some(zhuye_protocol::SteeringPriorityMirror::Now),
                agent,
                Some(rollback),
                cx,
            );
            cx.notify();
        } else {
            self.dispatch_submission_now(preview, items, workspace, None, agent, cx);
        }
    }

    /// 当后台事件通道出现 `LagGap` 丢消息时，按宿主机存活后台线程表校准本地运行态，消除幽灵呼吸灯。
    pub fn reconcile_background_with_host(&mut self, agent: &MinimalAgent, cx: &mut Context<Self>) {
        let live: std::collections::HashSet<String> = agent
            .live_background_session_ids()
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        if self.background.reconcile_with_host(&live) {
            cx.notify();
        }
    }

    /// 在不触发外部 `cx` 的测试场景更新全局配置镜像。
    #[cfg(test)]
    pub(crate) fn state_mut_for_test(&mut self) -> &mut crate::stores::types::AgentState {
        &mut self.state
    }
}
