//! `smart-switch` 主动配额轮询调度器（与 CLI `zhuye-exec::serve` 对齐）。
//!
//! 启用条件：
//! 1. `zhuye_plugin::bundled_plugin_enabled_with_profile("smart-switch", ...)` 为 true（默认开）；
//! 2. `[model_group]` 至少声明了一个带 `[model_group.credentials.quota]` 的凭据
//!    （即 `quota_tracker` 为 `Some`）且 `model_registry` 已构建。
//!
//! 后台按 [`zhuye_llm::SMART_SWITCH_POLL_SECS`] 周期调用 [`zhuye_llm::SmartSwitchController::poll_once`]：
//! - 提前冷却已耗尽凭据 / 解除已恢复凭据的冷却；
//! - 检测到新增整组耗尽时经 `session_tx` 广播 `EventMsg::Routing(RoutingEventKind::GroupDrained)`
//!   通知 GPUI `PlanFailoverController` 自动切组。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use zhuye_llm::{
    SMART_SWITCH_POLL_SECS, SharedModelRegistry, SharedQuotaTracker, SmartSwitchController,
};
use zhuye_protocol::{EVENT_ID_NONE, Event, EventMsg, RoutingEvent, RoutingEventKind};

use super::MinimalAgent;

/// 后台 smart-switch 轮询任务句柄；stop / drop 时优雅取消后台循环。
pub struct SmartSwitchHandle {
    cancel: CancellationToken,
}

impl SmartSwitchHandle {
    /// 取消后台轮询循环。
    pub fn stop(&mut self) {
        self.cancel.cancel();
    }
}

impl Drop for SmartSwitchHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// 按给定配置快照同步 smart-switch 后台轮询任务（先停旧再按需启新）。
pub fn sync_smart_switch_with_cfg(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    if let Some(mut prev) = agent.inner.smart_switch.lock().take() {
        prev.stop();
    }
    if !zhuye_plugin::bundled_plugin_enabled_with_profile(
        "smart-switch",
        cfg.plugins.profile,
        &cfg.plugins.enabled_plugins,
        &cfg.plugins.disabled_plugins,
    ) {
        return;
    }
    let Some(registry) = agent.inner.model_registry.lock().clone() else {
        return;
    };
    let Some(tracker) = agent.inner.quota_tracker.lock().clone() else {
        return;
    };
    if agent.platform_sink().is_none()
        && agent.inner.tokio_handle.read().is_none()
        && tokio::runtime::Handle::try_current().is_err()
    {
        tracing::debug!("[zhuye-gui] skip smart-switch spawn: no async runtime available");
        return;
    }

    let handle = spawn_poller(agent, registry, tracker);
    *agent.inner.smart_switch.lock() = Some(handle);
}

fn spawn_poller(
    agent: &MinimalAgent,
    registry: SharedModelRegistry,
    tracker: SharedQuotaTracker,
) -> SmartSwitchHandle {
    let cancel = CancellationToken::new();
    let child_cancel = cancel.clone();
    let controller = Arc::new(SmartSwitchController::new(registry, tracker));
    let session_tx = agent.global_event_tx();

    agent.spawn_task(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(SMART_SWITCH_POLL_SECS));
        let mut known_drained: HashSet<String> = HashSet::new();
        loop {
            tokio::select! {
                _ = child_cancel.cancelled() => return,
                _ = interval.tick() => {}
            }
            let results = controller.poll_once().await;
            tracing::debug!(
                polled = results.len(),
                "smart-switch: desktop poll round done"
            );
            for group in update_drained_groups(&mut known_drained, controller.drained_groups()) {
                let ev = Event::new(
                    EVENT_ID_NONE,
                    EventMsg::Routing(RoutingEvent {
                        kind: RoutingEventKind::GroupDrained,
                        role: "main".into(),
                        from_credential: Some(group),
                        to_credential: None,
                        reason: "all_credentials_drained".into(),
                        cooldown_until_ms: None,
                    }),
                );
                let _ = session_tx.send(ev);
            }
        }
    });

    SmartSwitchHandle { cancel }
}

/// 更新已知整组耗尽集合，仅返回本轮新进入耗尽状态的组 ID；恢复后再耗尽可重新通知。
pub(crate) fn update_drained_groups(
    known_drained: &mut HashSet<String>,
    current_drained: Vec<String>,
) -> Vec<String> {
    known_drained.retain(|g| current_drained.iter().any(|c| c == g));
    let mut newly_drained = Vec::new();
    for group in current_drained {
        if known_drained.insert(group.clone()) {
            newly_drained.push(group);
        }
    }
    newly_drained
}

impl MinimalAgent {
    /// 查询当前注册表中「整组全部凭据均处于活跃凭据级冷却」的模型组 ID 集合（不依赖在线额度 API）。
    pub fn drained_group_ids(&self) -> HashSet<String> {
        let Some(registry) = self.inner.model_registry.lock().clone() else {
            return HashSet::new();
        };
        let now = std::time::Instant::now();
        let mut drained = HashSet::new();
        for provider in registry.list() {
            let entries = registry.all_clients(&provider);
            if entries.is_empty() {
                continue;
            }
            let cooled: HashSet<String> = registry
                .cooldown_entries(&provider)
                .into_iter()
                .filter(|(_, e)| e.is_active(now))
                .map(|(l, _)| l)
                .collect();
            if entries.iter().all(|e| cooled.contains(&e.label)) {
                drained.insert(provider);
            }
        }
        drained
    }

    /// 判断指定模型组当前是否整组耗尽（组内有凭据且全部处于活跃凭据级冷却）。
    pub fn is_group_drained(&self, group_id: &str) -> bool {
        let target = group_id.trim();
        !target.is_empty() && self.drained_group_ids().contains(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_drained_groups_re_emits_after_recovery() {
        let mut known = HashSet::new();
        assert_eq!(
            update_drained_groups(&mut known, vec!["g1".into()]),
            vec!["g1".to_string()]
        );
        // 持续耗尽不重复告警
        assert!(update_drained_groups(&mut known, vec!["g1".into()]).is_empty());
        // 恢复后从已知集合移除
        assert!(update_drained_groups(&mut known, Vec::new()).is_empty());
        // 再次耗尽应重新告警
        assert_eq!(
            update_drained_groups(&mut known, vec!["g1".into()]),
            vec!["g1".to_string()]
        );
    }

    #[tokio::test]
    async fn sync_respects_disabled_plugin_and_missing_quota_tracker() {
        let agent = MinimalAgent::new_empty_isolated();
        let mut cfg = zhuye_config::load_from_str(
            r#"
[[model_group]]
id = "anthropic"
endpoint = "anthropic"
[[model_group.credentials]]
label = "plan-a"
api_key = "sk-a"
[model_group.credentials.quota]
window_secs = 3600
max_tokens = 1000
check_via = "zhipu"
"#,
        )
        .expect("config");

        *agent.inner.model_registry.lock() =
            Some(super::super::super::thread_factory::build_registry(&cfg));
        // 无 quota_tracker 时不启动轮询
        sync_smart_switch_with_cfg(&agent, &cfg);
        assert!(agent.inner.smart_switch.lock().is_none());

        // 安装 quota_tracker 后启用
        super::super::install_quota_tracker(&agent, &cfg);
        sync_smart_switch_with_cfg(&agent, &cfg);
        assert!(agent.inner.smart_switch.lock().is_some());

        // 显式禁用 smart-switch 后立即停止
        cfg.plugins.disabled_plugins = vec!["smart-switch".into()];
        sync_smart_switch_with_cfg(&agent, &cfg);
        assert!(agent.inner.smart_switch.lock().is_none());
    }

    #[test]
    fn drained_group_ids_requires_all_credentials_cooled_at_credential_level() {
        let agent = MinimalAgent::new_empty_isolated();
        let cfg = zhuye_config::load_from_str(
            r#"
[[model_group]]
id = "g1"
endpoint = "openai"
[[model_group.credentials]]
label = "k1"
api_key = "sk-1"
[[model_group.credentials]]
label = "k2"
api_key = "sk-2"
"#,
        )
        .expect("config");
        let reg = super::super::super::thread_factory::build_registry(&cfg);
        *agent.inner.model_registry.lock() = Some(reg.clone());

        assert!(!agent.is_group_drained("g1"));
        assert!(agent.drained_group_ids().is_empty());

        // 单模型级冷却不视为整组耗尽
        reg.mark_model_cooldown(
            "g1",
            "k1",
            "gpt-4o",
            Duration::from_secs(60),
            zhuye_llm::CooldownReason::RateLimited {
                retry_after_ms: 60_000,
            },
        );
        reg.mark_model_cooldown(
            "g1",
            "k2",
            "gpt-4o",
            Duration::from_secs(60),
            zhuye_llm::CooldownReason::RateLimited {
                retry_after_ms: 60_000,
            },
        );
        assert!(!agent.is_group_drained("g1"));

        // 仅一个凭据整组冷却仍不算整组耗尽
        reg.mark_cooldown(
            "g1",
            "k1",
            Duration::from_secs(60),
            zhuye_llm::CooldownReason::Auth,
        );
        assert!(!agent.is_group_drained("g1"));

        // 全部凭据进入凭据级冷却后视为整组耗尽
        reg.mark_cooldown(
            "g1",
            "k2",
            Duration::from_secs(60),
            zhuye_llm::CooldownReason::Auth,
        );
        assert!(agent.is_group_drained("g1"));
        assert!(agent.drained_group_ids().contains("g1"));
    }
}
