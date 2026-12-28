//! `AgentStore` 副作用调度与通知/重同步辅助实现（保持主 store 文件 ≤ 500 行）。

use std::time::Instant;

use gpui_kit::{App, Context};
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;

use crate::i18n::{I18nState, Locale, t, t_vars};
use crate::stores::agent_store::AgentStore;
use crate::stores::editor_store::EditorStoreHandle;
use crate::stores::notify::{
    NotifyGateInput, notify_pending_attention, should_notify_turn_complete, sync_dock_badge,
    truncate_notification_body,
};
use crate::stores::policy::clear_stale_prompt_selection;
use crate::stores::preferences::PreferencesStore;
use crate::stores::queue::{pop_next_for_active_session, select_queue_hold_reason};
use crate::stores::reducer::{PendingSystemNote, PendingToast, ReduceEffects, push_toast};
use crate::stores::turns::append_item;
use crate::stores::types::TurnItem;

impl AgentStore {
    pub(crate) fn materialize_toasts(&mut self, toasts: &[PendingToast], locale: Locale) {
        for item in toasts {
            let msg = if let Some(raw) = &item.raw_message {
                raw.clone()
            } else if let Some(key) = item.i18n_key {
                let pairs: Vec<(&str, &str)> =
                    item.vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
                t_vars(key, locale, &pairs)
            } else {
                continue;
            };
            push_toast(&mut self.state, item.kind, msg);
        }
    }

    pub(crate) fn materialize_system_notes(&mut self, notes: &[PendingSystemNote], locale: Locale) {
        for note in notes {
            let pairs: Vec<(&str, &str)> =
                note.vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let text = t_vars(note.i18n_key, locale, &pairs);
            append_item(
                &mut self.state.current.turns,
                &note.turn_id,
                TurnItem::SystemNote { text },
            );
        }
    }

    pub(crate) fn dispatch_effects(
        &mut self,
        is_turn_complete: bool,
        effects: ReduceEffects,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        if let Some((path, diff)) = effects.recorded_diff
            && let Some(editor) = cx.try_global::<EditorStoreHandle>().cloned()
        {
            editor.0.update(cx, |ed, cx| {
                ed.record_edit(&path, &diff, cx);
            });
        }

        if effects.clear_stale_prompt_selection
            && let Some(prefs) = cx.try_global::<PreferencesStore>()
        {
            clear_stale_prompt_selection(prefs, self.state.current.loaded_session_id.as_deref());
            let a = agent.clone();
            agent.spawn_task(async move {
                if let Err(err) = services::prompts::prompt_command(
                    &a,
                    zhuye_protocol::op_prompt::PromptAction::List,
                )
                .await
                {
                    tracing::warn!(error = %err, "刷新提示词列表失败");
                }
            });
        }

        if let Some((used, model, win_size)) = effects.auto_compact_check {
            let cfg_snapshot = agent.cfg_snapshot();
            if self
                .auto_compact
                .should_compact(used, model.as_deref(), win_size, &cfg_snapshot)
            {
                let a = agent.clone();
                agent.spawn_task(async move {
                    if let Err(err) = services::agent::compact(&a, None).await {
                        tracing::warn!(error = %err, "自动压缩触发失败");
                    }
                });
            }
        }

        if effects.refresh_sessions {
            NavController::trigger_session_refresh(cx);
        }

        if effects.routing_failover.is_some()
            || effects.quota_exhausted.is_some()
            || effects.error_failover_check.is_some()
        {
            self.handle_failover_effects(
                effects.routing_failover.as_ref(),
                effects.quota_exhausted.as_ref(),
                effects.error_failover_check.as_ref(),
                agent,
                cx,
            );
        }

        if is_turn_complete {
            self.maybe_notify_turn_complete(cx);
        }

        if effects.drain_queue {
            self.try_drain_queued_message(agent, cx);
        }
    }

    /// 当无在飞回合、无挂起交互、无活跃或未结束 Goal 且无待唤醒后台命令时，弹出并提交队首消息。
    pub(crate) fn try_drain_queued_message(
        &mut self,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        if select_queue_hold_reason(&self.state, self.goal_snapshot.as_ref()).is_none()
            && let Some(next) = pop_next_for_active_session(&mut self.state)
        {
            self.dispatch_submission_now(
                next.preview,
                next.items,
                next.workspace,
                None,
                agent.clone(),
                cx,
            );
        }
    }

    fn maybe_notify_turn_complete(&mut self, cx: &mut App) {
        let Some(opts) = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.read(|d| d.notify))
        else {
            return;
        };
        let now = Instant::now();
        let duration_ms = self
            .active_turn_started_at
            .take()
            .map(|(_, started)| now.duration_since(started).as_millis() as u64);
        let focused = is_any_window_active(cx);
        let gate = NotifyGateInput {
            focused,
            duration_ms,
            last_notified_at: self.last_turn_notify_at,
            now,
        };
        if !should_notify_turn_complete(&gate, &opts) {
            return;
        }
        let body = self
            .state
            .current
            .turns
            .last()
            .and_then(|turn| {
                turn.items.iter().rev().find_map(|item| match item {
                    TurnItem::AssistantText { text, .. } if !text.trim().is_empty() => {
                        Some(truncate_notification_body(text))
                    }
                    _ => None,
                })
            })
            .unwrap_or_else(|| t("notifications.turnComplete", I18nState::current_locale(cx)));
        self.last_turn_notify_at = Some(now);
        let title = t("notifications.turnTitle", I18nState::current_locale(cx));
        crate::os::send_system_notification("turn-complete", &title, &body, cx);
    }

    pub(crate) fn refresh_notifications_and_dock(
        &mut self,
        prev_pending: usize,
        new_pending: usize,
        locale: Locale,
        cx: &mut App,
    ) {
        if prev_pending == new_pending && self.dock_badge_synced {
            return;
        }
        let Some(opts) = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.read(|d| d.notify))
        else {
            return;
        };
        let total = crate::stores::notify::active_pending_interaction_count(
            &self.state,
            self.background.total_pending_count(),
        );
        sync_dock_badge(&opts, total);
        self.dock_badge_synced = true;
        if new_pending > prev_pending {
            notify_pending_attention("fg-pending", locale, &opts, is_any_window_active(cx), cx);
        }
    }

    pub(crate) fn trigger_background_resync(
        &mut self,
        session_id: String,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.resync_gen = self.resync_gen.wrapping_add(1);
        let req_gen = self.resync_gen;
        let entity = cx.entity().clone();
        let (tx, rx) = futures::channel::oneshot::channel::<Option<Vec<RolloutRecord>>>();
        let sid_clone = session_id.clone();
        agent.clone().spawn_task(async move {
            // 修复原因/依据：无论 UUID 解析或历史重放是否成功，都必须向消费端发送终态信号，
            // 避免 resync_pending 永久卡死在 true 导致后续序号缺口再也无法触发重同步。
            let result = match zhuye_protocol::ThreadId::parse_str(&sid_clone) {
                Ok(tid) => services::sessions::replay_session_records(tid).await.ok(),
                Err(_) => None,
            };
            let _ = tx.send(result);
        });
        cx.spawn(async move |_, cx| {
            let received = rx.await.ok().flatten();
            entity.update(cx, |store, cx| {
                if store.resync_gen != req_gen
                    || store.state.current.loaded_session_id.as_deref() != Some(session_id.as_str())
                {
                    return;
                }
                if let Some(records) = received {
                    store.hydrate_session_typed(session_id, &records, &agent, cx);
                } else {
                    store.seq_tracker.complete_resync();
                }
            });
        })
        .detach();
    }
}

use crate::ui::nav::NavController;
use zhuye_protocol::{EventMsg, RolloutRecord};

/// 判断当前协议事件是否涉及 Goal 状态收尾，需向宿主机重拉 Goal 快照。
pub(in crate::stores) fn is_goal_refresh_event(msg: &EventMsg) -> bool {
    matches!(msg, EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_))
        || matches!(
            msg,
            EventMsg::Error(err)
                if matches!(
                    err.code.as_str(),
                    "GOAL_VERIFY_FAILED"
                        | "GOAL_TURN_CAP"
                        | "GOAL_BUDGET_EXCEEDED"
                        | "GOAL_BLOCKED"
                        | "GOAL_NO_PROGRESS"
                )
        )
}

pub(crate) fn is_any_window_active(cx: &App) -> bool {
    cx.active_window().is_some()
}

pub(crate) fn sync_session_meta_from_records(
    cur: &mut crate::stores::session_state::SessionState,
    records: &[RolloutRecord],
    has_replayed_turns: bool,
) {
    if let Some((started_at, ws)) = records.iter().find_map(|r| match r {
        RolloutRecord::SessionMeta {
            started_at,
            workspace,
            ..
        } => Some((*started_at, workspace.clone())),
        _ => None,
    }) {
        if cur.started_at.is_none() {
            cur.started_at = Some(started_at);
        }
        if cur.workspace.is_none() {
            cur.workspace = Some(ws.unwrap_or_default());
        }
    }
    cur.session_list_synced = has_replayed_turns;
}

impl AgentStore {
    /// 仅在后端已实质落盘/产出首条内容或回合收尾时同步刷新侧栏与首页会话列表，规避提交瞬间 `0ms` 空壳竞态。
    pub(crate) fn maybe_refresh_sessions_for_foreground_batch(
        &mut self,
        events: &[zhuye_protocol::Event],
        cx: &mut gpui_kit::App,
    ) {
        let has_terminal = events.iter().any(|ev| {
            matches!(
                &ev.msg,
                EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_)
            )
        });
        let has_progress = events.iter().any(|ev| {
            matches!(
                &ev.msg,
                EventMsg::AgentMessage(_)
                    | EventMsg::AgentMessageDelta(_)
                    | EventMsg::ToolCallBegin(_)
                    | EventMsg::ToolCallEnd(_)
                    | EventMsg::PlanDraftUpdated(_)
                    | EventMsg::PlanReady(_)
                    | EventMsg::ContextCompacted(_)
            )
        });
        if has_terminal || (has_progress && !self.state.current.session_list_synced) {
            self.state.current.session_list_synced = true;
            NavController::trigger_session_refresh(cx);
        }
    }

    /// 后台会话产生成熟输出或回合终态时触发会话列表刷新，并返回本次是否触发了列表刷新。
    pub(crate) fn maybe_refresh_sessions_for_background_event(
        &mut self,
        session_id: &str,
        event: &zhuye_protocol::Event,
        cx: &mut gpui_kit::App,
    ) -> bool {
        let should_refresh = match &event.msg {
            EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_) | EventMsg::ShutdownComplete => {
                if let Some(bg) = self.background.get_mut(session_id) {
                    bg.session_list_synced = true;
                }
                true
            }
            EventMsg::AgentMessage(_)
            | EventMsg::AgentMessageDelta(_)
            | EventMsg::ToolCallBegin(_) => self
                .background
                .get_mut(session_id)
                .is_some_and(|bg| !std::mem::replace(&mut bg.session_list_synced, true)),
            _ => false,
        };
        if should_refresh {
            NavController::trigger_session_refresh(cx);
        }
        should_refresh
    }
}
