//! 热重载 / 挂载链路上带上限的插件等待与超时诊断清理辅助。

use std::sync::Arc;
use std::time::Duration;

use zhuye_core::AgentThread;

use crate::state::MinimalAgent;
use crate::state::agent::MinimalAgentInner;

/// 重载等待线程插件挂载就绪 / 挂载锁 / 钩子重载门禁的上限;超时只放弃等待,不取消挂载本身。
pub(crate) const PLUGIN_READY_TIMEOUT: Duration = Duration::from_secs(30);

const PLUGIN_WAIT_TIMEOUT_PREFIX: &str = "插件挂载未在 ";
const PLUGIN_WAIT_TIMEOUT_SUFFIX: &str = " 秒内就绪，已停止等待；插件就绪前该会话的回合会排队";

fn is_plugin_wait_timeout_reason(segment: &str) -> bool {
    segment.starts_with(PLUGIN_WAIT_TIMEOUT_PREFIX) && segment.ends_with(PLUGIN_WAIT_TIMEOUT_SUFFIX)
}

/// 有上限地等待线程插件挂载就绪:返回 `None` 表示就绪,或挂载已自行结束
/// (沿用原语义 —— 不阻断重载);`Some(reason)` 仅在等待超时时返回。
pub(crate) async fn wait_plugins_bounded(
    agent: &MinimalAgent,
    thread: &Arc<AgentThread>,
    timeout: Duration,
) -> Option<String> {
    match tokio::time::timeout(timeout, agent.wait_for_plugins(thread)).await {
        Ok(_) => None,
        Err(_) => Some(format!(
            "{PLUGIN_WAIT_TIMEOUT_PREFIX}{}{PLUGIN_WAIT_TIMEOUT_SUFFIX}",
            timeout.as_secs()
        )),
    }
}

/// 有上限地获取插件挂载锁,避免挂载卡死时连带挂死 `config_write_lock` 与会话切换锁。
pub(crate) async fn acquire_mount_lock_bounded<'a>(
    lock: &'a tokio::sync::Mutex<()>,
    timeout: Duration,
) -> Option<tokio::sync::MutexGuard<'a, ()>> {
    tokio::time::timeout(timeout, lock.lock()).await.ok()
}

/// 当前线程插件最终挂载就绪后,仅移除 `degraded_reason` 中的挂载等待超时提示,保留其他诊断。
pub(crate) fn clear_plugin_wait_timeout(inner: &MinimalAgentInner) {
    let base_reason = crate::state::model_spec::compute_degraded_reason(&inner.cfg.read());
    let mut degraded = inner.degraded_reason.lock();
    let Some(message) = degraded.as_deref() else {
        return;
    };
    let mut removed = false;
    let remaining: Vec<&str> = message
        .split("; ")
        .filter(|seg| {
            if is_plugin_wait_timeout_reason(seg) {
                removed = true;
                false
            } else {
                true
            }
        })
        .collect();
    if !removed {
        return;
    }
    *degraded = if remaining.is_empty() {
        base_reason
    } else {
        Some(remaining.join("; "))
    };
}
