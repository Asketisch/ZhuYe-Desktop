//! `smart-switch` 主动配额轮询调度器（与 CLI `zhuye-exec::serve` 对齐）。
//!
//! 启用条件：
//! 1. `zhuye_plugin::bundled_plugin_enabled("smart-switch", ...)` 为 true（默认开）；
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

/// 按 `agent.inner.cfg` 同步 smart-switch 后台轮询任务。
pub fn sync_smart_switch(agent: &MinimalAgent) {
    let cfg = agent.inner.cfg.read().clone();
    sync_smart_switch_with_cfg(agent, &cfg);
}

/// 按给定配置快照同步 smart-switch 后台轮询任务（先停旧再按需启新）。
pub fn sync_smart_switch_with_cfg(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    if let Some(mut prev) = agent.inner.smart_switch.lock().take() {
        prev.stop();
    }
    if !zhuye_plugin::bundled_plugin_enabled(
        "smart-switch",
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
    let session_tx = agent.session_tx();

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
}
