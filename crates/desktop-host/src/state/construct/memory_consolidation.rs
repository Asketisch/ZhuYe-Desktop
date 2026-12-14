//! 后台记忆整理 —— 定期把 MEMORY.md 的同名条目合并、剔除空条目。
//!
//! 「定期整理」是宿主侧的运维特性:核心层只提供 `Consolidator` 幂等纯函数
//! (无变化不写盘),间隔与触发留在宿主(与 exec headless 同款)。桌面按
//! agent 生命周期只起一个任务,每个周期整理**当时的前台工作区**(会话切换
//! 后跟着换工作区)。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use zhuye_memory::{ConsolidateStats, Consolidator, FileMemoryStore, MemoryScope};

use crate::state::MinimalAgent;

/// 整理间隔(秒):env `ZHUYE_MEMORY_CONSOLIDATE_SECS`(0 = 关闭;缺省 /
/// 非法值 = 默认 300;上限 86400 防误配),与 exec 同口径。
fn consolidate_interval_secs() -> u64 {
    const DEFAULT: u64 = 300;
    match std::env::var("ZHUYE_MEMORY_CONSOLIDATE_SECS") {
        Ok(raw) => raw.trim().parse::<u64>().unwrap_or(DEFAULT).min(86_400),
        Err(_) => DEFAULT,
    }
}

/// 跑一轮整理(Project + User 两个 scope),返回每个 scope 的统计。
pub(crate) fn consolidate_memory(
    workspace: &Path,
    user_data_dir: &Path,
    agent_name: &str,
) -> Vec<(MemoryScope, ConsolidateStats)> {
    Consolidator::new(
        Arc::new(FileMemoryStore::with_user_data_dir(
            workspace,
            user_data_dir,
        )),
        agent_name,
    )
    .run()
}

/// 起 agent 生命周期的后台记忆整理任务(重复 install 不重复起)。
///
/// sqlite 记忆后端下不起:整理直接改写 MEMORY.md,会绕过条目版本库(条目
/// 唯一性由 sqlite 写入路径保证)。
pub fn spawn_memory_consolidation(agent: &MinimalAgent) {
    if zhuye_memory::backend_from_env() == zhuye_memory::MemoryBackend::Sqlite {
        return;
    }
    let secs = consolidate_interval_secs();
    if secs == 0 {
        return;
    }
    if agent
        .inner
        .memory_consolidation_started
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let inner = Arc::downgrade(&agent.inner);
    agent.spawn_task(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(secs));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // interval 首 tick 立即返回:首轮跳过(刚启动,文件尚未形成)。
        interval.tick().await;
        loop {
            interval.tick().await;
            let Some(inner) = inner.upgrade() else {
                return;
            };
            let (workspace, agent_name, user_data_dir) = (
                inner.host_workspace.workspace(),
                inner.host_workspace.active_agent(),
                zhuye_config::paths::data_path_or_relative(&[]),
            );
            // 文件 I/O 放阻塞池,不占事件循环;失败只记日志
            // (`run` 内已逐 scope 降级,不中断任务)。
            let _ = tokio::task::spawn_blocking(move || {
                consolidate_memory(&workspace, &user_data_dir, &agent_name)
            })
            .await;
        }
    });
    tracing::info!(secs, "memory consolidation task spawned");
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_memory::MemoryStore;

    /// 同名条目(大小写差异)合并、空条目剔除:整理结果落盘生效。
    #[test]
    fn consolidation_pass_merges_same_topic_sections_in_place() {
        let workspace = tempfile::tempdir().unwrap();
        let user_data_dir = tempfile::tempdir().unwrap();
        let store = FileMemoryStore::with_user_data_dir(workspace.path(), user_data_dir.path());
        store
            .save(
                MemoryScope::User,
                "default",
                "## Deploy\nuse cargo\n\n## deploy\nrun tests\n\n## Empty\n",
            )
            .unwrap();
        store
            .save(
                MemoryScope::Project,
                "default",
                "## Build\ncargo build\n\n## build\ncargo build\n",
            )
            .unwrap();

        let stats = consolidate_memory(workspace.path(), user_data_dir.path(), "default");
        let stat_of = |scope| {
            stats
                .iter()
                .find(|(s, _)| *s == scope)
                .map(|(_, stat)| (stat.merged, stat.dropped_empty))
        };
        assert_eq!(stat_of(MemoryScope::User), Some((1, 1)));
        assert_eq!(stat_of(MemoryScope::Project), Some((1, 0)));
        assert_eq!(
            store.load(MemoryScope::User, "default").unwrap(),
            "## Deploy\nuse cargo\nrun tests\n"
        );
        // 幂等:无变化的一轮不再合并。
        let again = consolidate_memory(workspace.path(), user_data_dir.path(), "default");
        assert!(again.iter().all(|(_, stat)| stat.merged == 0));
    }
}
