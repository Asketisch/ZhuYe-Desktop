//! 输入侧提示注入守卫装配 —— 与 CLI（`zhuye-exec`）同构。
//!
//! F01 起默认开启（优先级：`ZHUYE_PROMPT_GUARD` env > `[prompt_guard].enabled` > `true`），
//! 同一份 `GuardStats` 共享给 `agent.inner.tools`（外部工具定义扫描）与每个会话的
//! `AgentConfig`（工具输出扫描 / 子代理 / 侧通道），使 `Op::QueryGuardStats` 返回完整统计。

use std::sync::Arc;

use zhuye_sanitize::{guard_stats::GuardStats, prompt_guard::PromptGuard};

use super::MinimalAgent;

pub(crate) type PromptGuardPair = (Option<Arc<PromptGuard>>, Option<Arc<GuardStats>>);

/// 判断提示注入守卫是否启用（`ZHUYE_PROMPT_GUARD` > `[prompt_guard].enabled` > `true`）。
pub(crate) fn is_enabled(cfg: &zhuye_config::ZhuyeConfig) -> bool {
    let env = std::env::var("ZHUYE_PROMPT_GUARD")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase());
    match env.as_deref() {
        Some("1") | Some("true") | Some("yes") => true,
        Some("0") | Some("false") | Some("no") => false,
        _ => cfg
            .prompt_guard
            .as_ref()
            .and_then(|s| s.enabled)
            .unwrap_or(true),
    }
}

/// 按配置同步共享 `(PromptGuard, GuardStats)` 并挂载到 `agent.inner.tools`。
///
/// 当守卫持续处于开启态时复用既有实例，避免重绑或开关外配置重载清空累计统计。
pub(crate) fn sync(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) -> PromptGuardPair {
    let enabled = is_enabled(cfg);
    let mut slot = agent.inner.prompt_guard.lock();
    let pair = if !enabled {
        (None, None)
    } else if let Some((Some(guard), Some(stats))) = slot.as_ref() {
        (Some(Arc::clone(guard)), Some(Arc::clone(stats)))
    } else {
        tracing::info!(
            "[zhuye-gui] prompt_guard enabled ([prompt_guard].enabled=false 或 ZHUYE_PROMPT_GUARD=0 可关闭)"
        );
        (
            Some(Arc::new(PromptGuard::new())),
            Some(Arc::new(GuardStats::new())),
        )
    };
    *slot = Some(pair.clone());
    drop(slot);
    agent
        .inner
        .tools
        .set_prompt_guard(pair.0.clone(), pair.1.clone());
    pair
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_defaults_to_enabled_and_preserves_shared_stats() {
        let mut cfg = zhuye_config::ZhuyeConfig::default();
        let agent = MinimalAgent::new_empty();
        // 注意不依赖进程外 ZHUYE_PROMPT_GUARD，显式配置覆盖测试开启/关闭两分支。
        cfg.prompt_guard = Some(zhuye_config::PromptGuardSection {
            enabled: Some(true),
        });
        let first = sync(&agent, &cfg);
        assert!(first.0.is_some() && first.1.is_some());
        assert!(agent.inner.tools.guard_stats_snapshot().is_some());

        // 连续启用时必须复用同一 GuardStats 实例（统计不因 rebind 清零）。
        let stats_arc = first.1.as_ref().unwrap();
        stats_arc.record_output_reviewed();
        let second = sync(&agent, &cfg);
        assert!(Arc::ptr_eq(stats_arc, second.1.as_ref().unwrap()));
        assert_eq!(
            agent
                .inner
                .tools
                .guard_stats_snapshot()
                .unwrap()
                .outputs_reviewed,
            1
        );

        // 显式关闭后，统计快照退回 None。
        cfg.prompt_guard = Some(zhuye_config::PromptGuardSection {
            enabled: Some(false),
        });
        let disabled = sync(&agent, &cfg);
        assert!(disabled.0.is_none() && disabled.1.is_none());
        assert!(agent.inner.tools.guard_stats_snapshot().is_none());
    }
}
