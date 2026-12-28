//! 窗口-会话严格绑定与统一作用域事件消费逻辑（从 `agent_store.rs` 拆出，守住 ≤ 500 行预算）。
//!
//! 唯一核心原则：**当前打开的桌面窗口只消费归属其绑定会话（或宿主级全局/允许的未绑定控制事件）的
//! 载荷，任何其他会话的流式增量与生命周期事件一律直转后台会话库 `BackgroundSessionsStore`**。

use std::time::Instant;

use gpui_kit::{App, Context};
use zhuye_desktop_host::ScopedSessionEvent;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::{EVENT_ID_NONE, Event, EventMsg};

use super::agent_store::AgentStore;
use crate::i18n::I18nState;
use crate::stores::agent_effects::is_any_window_active;
use crate::stores::notify::{
    active_pending_interaction_count, notify_pending_attention, sync_dock_badge,
};
use crate::stores::policy::read_permission_preference;
use crate::stores::preferences::PreferencesStore;
use crate::stores::reducer::reduce_event;

/// 桌面窗口当前绑定的会话态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSessionBinding<'a> {
    /// 未绑定会话（首页 / 新建会话草稿 / 打开新目录待发送首条消息）。
    Unbound,
    /// 正在异步切换加载目标会话 `target_sid`（此时原会话已退居后台，目标会话尚未完成水合）。
    Binding(&'a str),
    /// 已稳定绑定并正在窗口内展示会话 `loaded_sid`。
    Bound(&'a str),
}

impl AgentStore {
    /// 查询当前桌面窗口的会话绑定状态。
    pub fn window_binding(&self) -> WindowSessionBinding<'_> {
        if let Some(loaded) = self.state.current.loaded_session_id.as_deref() {
            WindowSessionBinding::Bound(loaded)
        } else if let Some(target) = self.binding_target_sid.as_deref() {
            WindowSessionBinding::Binding(target)
        } else {
            WindowSessionBinding::Unbound
        }
    }

    /// 异步切换到既有会话 `target_session_id` 前调用：立即降级旧会话并锁定过渡目标，阻止切换窗口期泄漏。
    pub fn begin_session_switch(&mut self, target_session_id: &str, cx: &mut Context<Self>) {
        if self.state.current.loaded_session_id.as_deref() == Some(target_session_id) {
            return;
        }
        self.reset_current_for_transition(Some(target_session_id.to_string()), cx);
        cx.notify();
    }

    /// 异步切换加载目标会话失败时清理过渡目标，避免窗口长时间停留在 `Binding` 态。
    pub fn fail_session_switch(&mut self, target_session_id: &str, cx: &mut Context<Self>) {
        if self.binding_target_sid.as_deref() == Some(target_session_id) {
            self.binding_target_sid = None;
            cx.notify();
        }
    }

    /// 回到新建草稿首页 / 打开新目录进入新会话前：无损托管旧会话，并清空当前窗口状态与绑定。
    pub fn clear_to_home(&mut self, cx: &mut Context<Self>) {
        self.pending_workspace_target = None;
        self.clear_to_home_with_workspace(None, None, cx);
    }

    /// 清空当前会话绑定并保留目标工作区信息（本地或远程目录点击「新建会话」直达 Hero），返回过渡代际。
    pub fn clear_to_home_with_workspace(
        &mut self,
        remote_host: Option<String>,
        ws_path: Option<String>,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.reset_current_for_transition(None, cx);
        self.pending_workspace_gen = self.pending_workspace_gen.wrapping_add(1);
        self.pending_workspace_target = ws_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| (remote_host.clone(), p.to_string()));
        self.state.current.remote_host = remote_host;
        self.state.current.workspace = ws_path;
        cx.notify();
        self.pending_workspace_gen
    }

    /// 工作区异步切换完成或失败后按代际清除过渡态目标，避免先完成的旧请求误清后续切换目标。
    pub fn clear_pending_workspace_target(&mut self, expected_gen: u64, cx: &mut Context<Self>) {
        if self.pending_workspace_gen == expected_gen
            && self.pending_workspace_target.take().is_some()
        {
            cx.notify();
        }
    }

    fn reset_current_for_transition(&mut self, next_binding_target: Option<String>, cx: &App) {
        if let Some(sid) = self.state.current.loaded_session_id.clone() {
            self.background.demote(&sid, &self.state.current);
        }
        let is_unbound_transition = next_binding_target.is_none();
        self.binding_target_sid = next_binding_target;
        self.seq_tracker.reset();
        let (next_mode, next_policy, next_effort) = cx
            .try_global::<PreferencesStore>()
            .map(|p| {
                (
                    read_permission_preference(p, None).unwrap_or_else(|| "auto".to_string()),
                    crate::stores::policy::read_approval_policy(p, None),
                    crate::stores::policy::read_effort_preference(p, None),
                )
            })
            .unwrap_or_else(|| {
                (
                    "auto".to_string(),
                    zhuye_protocol::ApprovalPolicy::Auto,
                    None,
                )
            });
        self.state.current.reset(next_mode);
        if is_unbound_transition {
            if let Some(host) = cx.try_global::<crate::app::HostRuntime>() {
                host.agent.set_pinned_approval_policy(None, next_policy);
                if let Some(effort) = next_effort {
                    host.agent.set_pinned_effort(None, effort);
                }
            }
            if let Some(effort) = next_effort {
                self.state.current.session = Some(crate::stores::types::SessionConfigMirror {
                    session_id: String::new(),
                    model: String::new(),
                    provider: String::new(),
                    effort: Some(effort),
                });
            }
        }
        self.goal_snapshot = None;
    }

    /// 消费来自统一 FIFO 作用域通道的事件批次，按窗口当前绑定会话严格分流。
    pub fn ingest_scoped_batch(
        &mut self,
        scoped_events: &[ScopedSessionEvent],
        had_lag_gap: bool,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let mut fg_events: Vec<Event> = Vec::new();
        let mut bg_changed = false;

        for scoped in scoped_events {
            let binding = self.window_binding();
            match (scoped.session_id.as_deref(), binding) {
                // 1. 来源会话严格匹配当前窗口展示会话 → 进入前台归约
                (Some(src), WindowSessionBinding::Bound(loaded)) if src == loaded => {
                    fg_events.push(scoped.event.clone());
                }
                // 2. 来源为其他会话（或目标会话尚在异步加载中）→ 仅更新后台会话库，严禁污染当前窗口
                (Some(src), _) => {
                    bg_changed |= self.ingest_background_event_quiet(src, &scoped.event, cx);
                }
                // 3. 无会话作用域事件：仅允许宿主机全局基础设施事件与“纯未绑定首页态”控制事件
                (None, cur_binding) => {
                    if is_global_host_event(&scoped.event.msg)
                        || (matches!(cur_binding, WindowSessionBinding::Unbound)
                            && is_unbound_home_allowed(&scoped.event))
                    {
                        fg_events.push(scoped.event.clone());
                    } else {
                        tracing::debug!(
                            binding = ?cur_binding,
                            event_id = %scoped.event.id,
                            "已拦截无会话作用域或跨状态残留事件，防止污染当前窗口"
                        );
                    }
                }
            }
        }

        if fg_events.is_empty() && !had_lag_gap {
            if bg_changed {
                cx.notify();
            }
            return;
        }

        self.apply_foreground_events_inner(&fg_events, had_lag_gap, agent, cx);
        if had_lag_gap {
            self.reconcile_background_with_host(agent, cx);
        }
    }

    /// 批量消费前台协议事件（供直喂合成事件切片的单元测试路径沿用；生产主路径走 [`Self::ingest_scoped_batch`]）。
    pub fn ingest_foreground_batch(
        &mut self,
        events: &[Event],
        had_lag_gap: bool,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        self.apply_foreground_events_inner(events, had_lag_gap, agent, cx);
    }

    fn apply_foreground_events_inner(
        &mut self,
        events: &[Event],
        had_lag_gap: bool,
        agent: &MinimalAgent,
        cx: &mut Context<Self>,
    ) {
        let mut need_resync = had_lag_gap
            && self.state.current.loaded_session_id.is_some()
            && self.seq_tracker.mark_lagged_resync();
        let mut combined_effects: Vec<(bool, _)> = Vec::new();
        let locale = I18nState::current_locale(cx);
        let prev_pending = self.pending_interaction_count();

        let mut should_refresh_goal = false;
        let mut has_goal_error_in_batch = false;
        for event in events {
            if self.seq_tracker.observe(event) {
                need_resync = true;
            }
            if matches!(&event.msg, EventMsg::TurnStarted(_)) {
                self.active_turn_started_at = Some((event.id.clone(), Instant::now()));
            }
            if matches!(&event.msg, EventMsg::PermissionModeChanged(_)) {
                self.pending_permission_sync = false;
            }
            if crate::stores::agent_effects::is_goal_refresh_event(&event.msg) {
                should_refresh_goal = true;
            }
            if matches!(&event.msg, EventMsg::Error(err) if err.code.starts_with("GOAL_")) {
                has_goal_error_in_batch = true;
            }
            let is_turn_complete = matches!(&event.msg, EventMsg::TurnComplete(_));
            let effects = reduce_event(&mut self.state, event);
            self.materialize_toasts(&effects.toasts, locale);
            self.materialize_system_notes(&effects.system_notes, locale);
            combined_effects.push((is_turn_complete, effects));
        }

        // 先同步 Goal 快照再派发副作用：Goal 达成尾轮 TurnComplete 可即时放行队列，
        // Goal 仍活跃或异常落盘为 recoverable_goal 时继续拦截自动排空。
        self.sync_goal_snapshot_for_window(agent, should_refresh_goal);
        if has_goal_error_in_batch {
            self.state.current.awaiting_continuation = false;
        }

        // 先驱动附属 side-effects，再统一发出单次通知（避免流式批内克隆完整 EventMsg）。
        for (is_turn_complete, mut effects) in combined_effects {
            if has_goal_error_in_batch {
                effects.drain_queue = false;
            }
            self.dispatch_effects(is_turn_complete, effects, agent, cx);
        }

        let new_pending = self.pending_interaction_count();
        self.refresh_notifications_and_dock(prev_pending, new_pending, locale, cx);
        self.maybe_refresh_sessions_for_foreground_batch(events, cx);

        if need_resync && let Some(sid) = self.state.current.loaded_session_id.clone() {
            self.trigger_background_resync(sid, agent.clone(), cx);
        }

        cx.notify();
    }

    /// 仅当窗口确已绑定会话且宿主机 `bound_session_id` 一致时才同步 Goal 快照，避免切回首页/他处误读旧会话 Goal。
    pub(super) fn sync_goal_snapshot_for_window(
        &mut self,
        agent: &MinimalAgent,
        should_refresh_goal: bool,
    ) {
        let host_matches_window = self.state.current.loaded_session_id.is_some()
            && agent.bound_session_id().is_none_or(|bid| {
                self.state.current.loaded_session_id.as_deref() == Some(bid.to_string().as_str())
            });
        if !host_matches_window {
            self.state.current.goal_active = false;
            self.goal_snapshot = None;
            return;
        }
        match agent.goal_snapshot() {
            Some(snapshot) => {
                self.state.current.goal_active = true;
                self.goal_snapshot = Some(snapshot);
                self.state.current.recoverable_goal = None;
            }
            None if should_refresh_goal || self.goal_snapshot.is_some() => {
                self.state.current.goal_active = false;
                self.goal_snapshot = None;
                if let Some(bid) = agent.bound_session_id() {
                    if let Some(sidecar) =
                        zhuye_desktop_host::services::sessions::read_goal_sidecar_state(bid)
                    {
                        self.state.current.recoverable_goal = sidecar;
                    } else if self
                        .state
                        .current
                        .recoverable_goal
                        .as_ref()
                        .and_then(|r| r.stop_code.as_deref())
                        != Some("legacy_interrupted")
                    {
                        self.state.current.recoverable_goal = None;
                    }
                }
                if self.state.current.recoverable_goal.is_some() {
                    self.state.current.awaiting_continuation = false;
                }
            }
            None => {}
        }
    }

    /// 消费后台会话事件并同步更新 Dock/未决徽标。
    pub fn ingest_background_event(
        &mut self,
        session_id: &str,
        event: &Event,
        cx: &mut Context<Self>,
    ) {
        if self.ingest_background_event_quiet(session_id, event, cx) {
            cx.notify();
        }
    }

    pub(crate) fn ingest_background_event_quiet(
        &mut self,
        session_id: &str,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.state.current.loaded_session_id.as_deref() == Some(session_id) {
            return false;
        }
        let prev = self.background.total_pending_count();
        let prev_live = self
            .background
            .live_session_count(self.state.current.loaded_session_id.as_deref());
        self.background.ingest(session_id, event);
        let refreshed = self.maybe_refresh_sessions_for_background_event(session_id, event, cx);
        let next = self.background.total_pending_count();
        let next_live = self
            .background
            .live_session_count(self.state.current.loaded_session_id.as_deref());
        if (next != prev || !self.dock_badge_synced)
            && let Some(opts) = cx
                .try_global::<PreferencesStore>()
                .map(|p| p.read(|d| d.notify))
        {
            let total = active_pending_interaction_count(&self.state, next);
            sync_dock_badge(&opts, total);
            self.dock_badge_synced = true;
            if next > prev {
                let locale = I18nState::current_locale(cx);
                let focused = is_any_window_active(cx);
                notify_pending_attention(&format!("bg:{session_id}"), locale, &opts, focused, cx);
            }
        }
        refreshed
            || next != prev
            || next_live != prev_live
            || is_sidebar_visible_bg_event(&event.msg)
    }
}

/// 判定后台会话事件是否影响侧栏或徽标可见元数据（排除高频流式文本/工具 delta）。
fn is_sidebar_visible_bg_event(msg: &EventMsg) -> bool {
    matches!(
        msg,
        EventMsg::TurnStarted(_)
            | EventMsg::TurnComplete(_)
            | EventMsg::TurnAborted(_)
            | EventMsg::TurnRewound(_)
            | EventMsg::SubmissionClosed
            | EventMsg::ShutdownComplete
            | EventMsg::SessionConfigured(_)
            | EventMsg::SessionTitleUpdated(_)
            | EventMsg::AgentMessage(_)
            | EventMsg::AgentMessageReset(_)
            | EventMsg::BackgroundTaskUpdated(_)
            | EventMsg::ApprovalRequest(_)
            | EventMsg::AskUserQuestion(_)
            | EventMsg::AskUserInput(_)
            | EventMsg::McpElicitation(_)
            | EventMsg::PlanRequest(_)
            | EventMsg::PlanReady(_)
            | EventMsg::PlanApproved(_)
            | EventMsg::PlanRejected(_)
            | EventMsg::InteractionResolved(_)
            | EventMsg::PendingInteractions(_)
    ) || matches!(msg, EventMsg::Custom(ev) if ev.kind == "zhuye.remote_user_input")
}

/// 不隶属单会话的宿主机级全局事件（可在任意窗口绑定状态下更新全局状态，不写入 `turns`）。
fn is_global_host_event(msg: &EventMsg) -> bool {
    matches!(
        msg,
        EventMsg::McpServerStarted(_)
            | EventMsg::McpServerFailed(_)
            | EventMsg::McpToolInvoked(_)
            | EventMsg::McpElicitation(_)
            | EventMsg::LspServerStarted(_)
            | EventMsg::LspServerFailed(_)
            | EventMsg::PluginLoaded(_)
            | EventMsg::PluginsConfigured(_)
            | EventMsg::PluginState(_)
            | EventMsg::ConfigReloaded(_)
            | EventMsg::ExtensionsRescanned(_)
            | EventMsg::GuardStats(_)
            | EventMsg::QuotaExhausted(_)
            | EventMsg::Routing(_)
            | EventMsg::CollabStarted(_)
            | EventMsg::CollabMessage(_)
            | EventMsg::CollabFinished(_)
            | EventMsg::SideChannelStarted(_)
            | EventMsg::SideChannelFinished(_)
            | EventMsg::SideChannelStatus(_)
    )
}

/// 仅在窗口处于纯净未绑定首页态时允许生效的控制事件（如首页提示词切换、未建会话错误提示）。
fn is_unbound_home_allowed(event: &Event) -> bool {
    match &event.msg {
        EventMsg::PromptList(_)
        | EventMsg::PromptSwitched(_)
        | EventMsg::PermissionModeChanged(_) => true,
        EventMsg::Error(err) => {
            event.id.is_empty() || event.id == EVENT_ID_NONE || err.code.starts_with("PROMPT_")
        }
        _ => false,
    }
}
