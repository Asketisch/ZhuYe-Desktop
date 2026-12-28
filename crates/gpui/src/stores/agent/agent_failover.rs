//! `AgentStore` 跨模型组 Failover 副作用：证据评估、持久化切组与落盘结果处理。
//!
//! 决策口径见 [`crate::stores::failover`]：只认模型组级证据，目标严格按
//! `[routing.main].fallbacks` 声明顺序选取。

use gpui_kit::Context;
use zhuye_desktop_host::services;
use zhuye_desktop_host::state::MinimalAgent;

use crate::i18n::{I18nState, t_vars};
use crate::stores::agent_store::AgentStore;
use crate::stores::failover::ErrorSignal;
use crate::stores::preferences::PreferencesStore;
use crate::stores::reducer::push_toast;
use crate::stores::types::now_ms;
use crate::ui::nav::NavController;

impl AgentStore {
    pub(super) fn handle_failover_effects(
        &mut self,
        routing_failover: Option<&zhuye_protocol::event_msg::RoutingEvent>,
        quota_exhausted: Option<&zhuye_protocol::event_msg::QuotaExhaustedEvent>,
        error_failover_check: Option<&(String, String, Option<serde_json::Value>)>,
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
        let ctx = crate::stores::failover::FailoverContext {
            cfg: &cfg_snapshot,
            enabled_groups: &enabled_groups,
            drained_groups: &drained_groups,
            auto_failover,
        };

        // 三个触发源按证据强度依次评估：引擎路由信号 → 额度耗尽事件 → 错误判决。
        let mut outcome = crate::stores::policy::FailoverOutcome::None;
        if let Some(ev) = routing_failover {
            let cooldowns = (ev.kind == zhuye_protocol::event_msg::RoutingEventKind::GroupDrained)
                .then(|| {
                    ev.from_credential
                        .as_deref()
                        .map(|g| agent.group_cooldown_reasons(g))
                })
                .flatten();
            outcome = self
                .failover
                .evaluate_routing(ev, &ctx, cooldowns.as_deref());
        }
        if matches!(outcome, crate::stores::policy::FailoverOutcome::None)
            && let Some(ev) = quota_exhausted
        {
            outcome = self.failover.evaluate_quota_exhausted(ev, &ctx);
        }
        if matches!(outcome, crate::stores::policy::FailoverOutcome::None)
            && let Some((code, msg, det)) = error_failover_check
        {
            outcome = self.failover.evaluate_error(
                ErrorSignal {
                    code: code.as_str(),
                    message: msg.as_str(),
                    details: det.as_ref(),
                },
                None,
                &ctx,
            );
        }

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
                        match services::config::switch_active_group(&a, &to_req).await {
                            Ok(()) => Ok(()),
                            Err(err) => {
                                // 配置已落盘但运行时重载失败：切组事实上已生效，按成功处理，
                                // 只记告警，不再回退提示用户切组失败。
                                let persisted = err
                                    .msg
                                    .starts_with("config saved, but runtime reload failed:");
                                tracing::warn!(
                                    error = %err,
                                    persisted,
                                    "持久化 failover 模型组失败"
                                );
                                if persisted { Ok(()) } else { Err(err.msg) }
                            }
                        }
                    })
                    .await;
                entity.update(cx, |store, cx| match res {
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
        // 修复原因/依据：无 HostRuntime 降级路径不会回调 Store 实体，不能将 in_flight_target 永久留在飞行态。
        self.failover.record_switch_failed(&to_group);
        agent.spawn_task(async move {
            if let Err(err) = services::config::switch_active_group(&a, &to_group).await {
                tracing::warn!(error = %err, "持久化 failover 模型组失败");
            }
        });
    }
}
