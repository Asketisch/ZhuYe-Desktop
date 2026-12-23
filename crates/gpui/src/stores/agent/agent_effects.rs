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
use crate::stores::queue::{
    pop_next_for_active_session, select_has_pending_interaction, select_is_turn_running,
};
use crate::stores::reducer::{PendingSystemNote, PendingToast, ReduceEffects, push_toast};
use crate::stores::turns::append_item;
use crate::stores::types::{TurnItem, now_ms};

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
                let _ = services::prompts::prompt_command(
                    &a,
                    zhuye_protocol::op_prompt::PromptAction::List,
                )
                .await;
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
                    let _ = services::agent::compact(&a, None).await;
                });
            }
        }

        if effects.routing_failover.is_some() || effects.quota_exhausted.is_some() {
            self.handle_failover_effects(
                effects.routing_failover.as_ref(),
                effects.quota_exhausted.as_ref(),
                agent,
                cx,
            );
        }

        if is_turn_complete {
            self.maybe_notify_turn_complete(cx);
        }

        if effects.drain_queue
            && !select_is_turn_running(&self.state)
            && !select_has_pending_interaction(&self.state)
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

    fn handle_failover_effects(
        &mut self,
        routing_failover: Option<&zhuye_protocol::event_msg::RoutingEvent>,
        quota_exhausted: Option<&zhuye_protocol::event_msg::QuotaExhaustedEvent>,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let auto_failover = cx
            .try_global::<PreferencesStore>()
            .is_none_or(|p| p.read(|d| d.auto_failover));
        let (cfg_snapshot, catalog) = services::config::load_config_and_catalog(agent);
        let enabled_groups: std::collections::HashSet<String> = cfg_snapshot
            .model_group
            .iter()
            .map(|g| g.id.trim())
            .filter(|id| !id.is_empty() && catalog.is_provider_enabled(id))
            .map(str::to_string)
            .collect();
        let drained_groups = agent.drained_group_ids();

        let outcome = if let Some(ev) = routing_failover {
            self.failover.evaluate_routing(
                ev,
                &cfg_snapshot,
                &enabled_groups,
                &drained_groups,
                auto_failover,
            )
        } else {
            crate::stores::policy::FailoverOutcome::None
        };
        let outcome = match (outcome, quota_exhausted) {
            (crate::stores::policy::FailoverOutcome::None, Some(ev)) => {
                self.failover.evaluate_quota_exhausted(
                    ev,
                    &cfg_snapshot,
                    &enabled_groups,
                    &drained_groups,
                    auto_failover,
                )
            }
            (other, _) => other,
        };

        let locale = I18nState::current_locale(cx);
        match outcome {
            crate::stores::policy::FailoverOutcome::None => {}
            crate::stores::policy::FailoverOutcome::TemporaryFallback {
                from_group,
                to_group,
                reason,
            } => {
                self.state.plan_failover = Some(crate::stores::types::PlanFailoverBanner {
                    from: from_group,
                    to: to_group,
                    reason,
                    at: now_ms(),
                    temporary: true,
                });
            }
            crate::stores::policy::FailoverOutcome::NoFallback { from_group, .. } => {
                let msg = t_vars(
                    "failover.noFallbackConfigured",
                    locale,
                    &[("from", from_group.as_str())],
                );
                push_toast(&mut self.state, crate::stores::types::ToastKind::Warn, msg);
            }
            crate::stores::policy::FailoverOutcome::Switch(decision) => {
                self.apply_failover_group_switch(
                    decision.from_group,
                    decision.to_group,
                    decision.reason,
                    agent,
                    cx,
                );
            }
        }
    }

    fn apply_failover_group_switch(
        &mut self,
        from_group: String,
        to_group: String,
        reason: String,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let locale = I18nState::current_locale(cx);
        let entity = cx.entity().clone();
        if let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned() {
            cx.spawn(async move |_, cx| {
                let to_req = to_group.clone();
                let res = host
                    .spawn_agent(|a| async move {
                        services::config::switch_active_group(&a, &to_req)
                            .await
                            .map_err(|e| e.msg)
                    })
                    .await;
                let _ = entity.update(cx, |store, cx| match res {
                    Ok(Ok(())) => {
                        store.failover.record_switch_committed();
                        store.state.plan_failover =
                            Some(crate::stores::types::PlanFailoverBanner {
                                from: from_group.clone(),
                                to: to_group.clone(),
                                reason: reason.clone(),
                                at: now_ms(),
                                temporary: false,
                            });
                        let msg = t_vars(
                            "failover.switchedBanner",
                            locale,
                            &[("from", from_group.as_str()), ("to", to_group.as_str())],
                        );
                        push_toast(&mut store.state, crate::stores::types::ToastKind::Warn, msg);
                        NavController::notify_model_config_changed(cx);
                        store.refresh_goal_from_host(&host.agent, cx);
                    }
                    Ok(Err(err)) => {
                        tracing::warn!(error = %err, to_group = %to_group, "持久化 failover 模型组失败");
                        store.failover.record_switch_failed(&to_group);
                        push_toast(
                            &mut store.state,
                            crate::stores::types::ToastKind::Error,
                            err,
                        );
                        cx.notify();
                    }
                    Err(join_err) => {
                        let msg = format!("failover 切换任务异常终止: {join_err}");
                        tracing::warn!(error = %msg, to_group = %to_group);
                        store.failover.record_switch_failed(&to_group);
                        push_toast(
                            &mut store.state,
                            crate::stores::types::ToastKind::Error,
                            msg,
                        );
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        let a = agent.clone();
        agent.spawn_task(async move {
            if let Err(err) = services::config::switch_active_group(&a, &to_group).await {
                tracing::warn!(error = %err, "持久化 failover 模型组失败");
            }
        });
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
        &self,
        session_id: String,
        agent: MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let entity = cx.entity().clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let sid_clone = session_id.clone();
        agent.clone().spawn_task(async move {
            if let Ok(tid) = zhuye_protocol::ThreadId::parse_str(&sid_clone)
                && let Ok(records) = services::sessions::replay_session_records(tid).await
            {
                let _ = tx.send(records);
            }
        });
        cx.spawn(async move |_, cx| {
            if let Ok(records) = rx.await {
                entity.update(cx, |store, cx| {
                    if store.state.current.loaded_session_id.as_deref() == Some(session_id.as_str())
                    {
                        store.hydrate_session_typed(session_id, &records, &agent, cx);
                    }
                });
            }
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

    /// 后台会话产生成熟输出或回合终态时触发会话列表刷新，维持列表进度与计数同步。
    pub(crate) fn maybe_refresh_sessions_for_background_event(
        &mut self,
        session_id: &str,
        event: &zhuye_protocol::Event,
        cx: &mut gpui_kit::App,
    ) {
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
    }
}
