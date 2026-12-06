//! exec 专属工具的桌面注册 —— `memory` / `preference` / `cron` / `queue` / `goal`。
//!
//! 这五个工具定义在 `zhuye-exec`(headless 可执行所在的 crate),没有共享
//! 单源;本模块按 exec headless 的注册口径把它们接到桌面共享工具表,不
//! 复制工具逻辑:
//! - `memory` / `preference`:随会话装配(`M4BootstrapOutput` 的记忆栈与
//!   偏好库路径),Runtime 来源,套权限 floor;
//! - `cron`:Builtin 来源,绑定 agent 级 cron 调度器;
//! - `queue` / `goal`:仅当 bundled 插件 `goal-queue` 启用,Builtin 来源,
//!   队列 driver 句柄存进 agent(换会话或停用插件时收尾)。

use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_protocol::ThreadId;
use zhuye_stream::{GoalProbeSnapshot, GoalProbeStatus, QueueScheduler};
use zhuye_tools::ToolRegistry;

use super::MinimalAgent;

/// 已接线的 goal-queue:会话 id 用于识别「同一会话已接线」(不重复起
/// driver),driver 句柄在换会话或停用插件时收尾。
pub(crate) struct GoalQueueWiring {
    thread_id: ThreadId,
    driver: zhuye_stream::QueueDriverHandle,
}

/// 注册会话级记忆工具:`memory`(list / read / write / remove)与
/// `preference`(observe / list)。与 exec `register_exec_m4_tools` 同款:
/// 走 Runtime 来源(权限 floor + 工具定义扫描),`memory` 的审计记录定位到
/// 本会话的 rollout。
pub fn register_memory_tools(
    tools: &Arc<ToolRegistry>,
    out: &zhuye_session::M4BootstrapOutput,
    agent_name: &str,
    thread_id: ThreadId,
) {
    tools.register_runtime_tool(Arc::new(
        zhuye_exec::MemoryTool::with_editor(
            out.memory_stack.file.clone(),
            out.memory_stack.editor(),
            agent_name.to_string(),
        )
        .with_session(zhuye_rollout::path::default_base(), thread_id),
    ));
    tools.register_runtime_tool(Arc::new(zhuye_exec::PreferenceTool::new(
        &out.preferences_path,
    )));
}

/// 注册模型侧 `cron` 工具(Builtin 来源,与 exec 同款)。调度器是 agent 级
/// 单例,rebind 时只换 sender,工具持有同一份。
pub fn register_cron_tool(tools: &Arc<ToolRegistry>, scheduler: Arc<zhuye_stream::CronScheduler>) {
    tools.register(Arc::new(zhuye_exec::CronTool::new(scheduler)));
}

/// bundled 插件 `goal-queue` 是否启用(与 exec `goal_queue_plugin_enabled`
/// 同一判定源)。
fn goal_queue_enabled(cfg: &zhuye_config::ZhuyeConfig) -> bool {
    zhuye_plugin::bundled_plugin_enabled(
        "goal-queue",
        &cfg.plugins.enabled_plugins,
        &cfg.plugins.disabled_plugins,
    )
}

/// `GoalStatus` → 队列探针状态映射(与 exec headless 的 `goal_status_to_probe`
/// 同款;`zhuye-stream` 不依赖 `zhuye-goal`,只能经宿主侧闭包解耦)。
fn goal_status_to_probe(status: zhuye_goal::GoalStatus) -> GoalProbeStatus {
    match status {
        zhuye_goal::GoalStatus::Active => GoalProbeStatus::Active,
        zhuye_goal::GoalStatus::Paused => GoalProbeStatus::Paused,
        zhuye_goal::GoalStatus::Blocked => GoalProbeStatus::Blocked,
        zhuye_goal::GoalStatus::BudgetLimited => GoalProbeStatus::BudgetLimited,
        zhuye_goal::GoalStatus::Complete => GoalProbeStatus::Complete,
    }
}

/// 按会话线程建队列调度器:出队经线程的提交通道拿 per-turn 事件通道,
/// goal 探针读线程 `AgentConfig.goal` 槽;持久化到会话级队列存储。
fn queue_scheduler(thread: &Arc<AgentThread>, sid: ThreadId) -> Arc<QueueScheduler> {
    let thread_for_queue = Arc::clone(thread);
    let submitter: zhuye_stream::TurnSubmitter = Arc::new(move |submission| {
        let thread = Arc::clone(&thread_for_queue);
        Box::pin(async move { Some(thread.submit(submission).await.into_receiver()) })
    });
    let probe_slot = thread.config().goal.clone();
    let probe: zhuye_stream::GoalProbe = Arc::new(move || {
        let controller = probe_slot.read().clone();
        match controller.as_ref().and_then(|c| c.snapshot()) {
            // 活跃(或 Paused 等):state 仍在,直接映射。
            Some(state) => GoalProbeSnapshot {
                status: goal_status_to_probe(state.status),
                turns: state.turn_count,
            },
            // state 已 clear:终态记忆区分 met / blocked / 预算尽;
            // 无记忆 = 未进入 / 已退出(None)。
            None => {
                let controller = controller.as_ref();
                GoalProbeSnapshot {
                    status: controller
                        .and_then(|c| c.outcome())
                        .map_or(GoalProbeStatus::None, goal_status_to_probe),
                    turns: 0,
                }
            }
        }
    });
    let mut scheduler = QueueScheduler::new(Some(thread.submission_sender()), sid)
        .with_turn_submitter(submitter)
        .with_goal_probe(probe);
    if let Some(base) = zhuye_stream::default_queue_base() {
        scheduler = scheduler.with_store(zhuye_stream::queue_store_path_for(&base, &sid));
    }
    Arc::new(scheduler)
}

fn install_goal_queue(agent: &MinimalAgent, thread: &Arc<AgentThread>, sid: ThreadId) {
    let mut slot = agent.inner.goal_queue.lock();
    if slot.as_ref().is_some_and(|wired| wired.thread_id == sid) {
        return;
    }
    // 旧会话的队列 driver 收尾(新会话接管 `queue` / `goal` 两个工具名)。
    if let Some(mut previous) = slot.take() {
        previous.driver.stop();
    }
    let scheduler = queue_scheduler(thread, sid);
    let tools = agent.tools();
    tools.register(Arc::new(zhuye_exec::QueueTool::new(scheduler.clone())));
    tools.register(Arc::new(zhuye_exec::GoalTool::new(
        thread.submission_sender(),
        thread.config().goal.clone(),
    )));
    let driver = (*scheduler).clone().start(2);
    *slot = Some(GoalQueueWiring {
        thread_id: sid,
        driver,
    });
}

/// 线程构造后按 `goal-queue` 插件门同步模型侧 `queue` / `goal` 工具:启用
/// 即接线(同一会话已接线则不动),停用则反注册并停掉 driver。
pub fn wire_goal_queue(
    agent: &MinimalAgent,
    thread: &Arc<AgentThread>,
    sid: ThreadId,
    cfg: &zhuye_config::ZhuyeConfig,
) {
    if goal_queue_enabled(cfg) {
        install_goal_queue(agent, thread, sid);
        return;
    }
    let tools = agent.tools();
    tools.unregister("queue");
    tools.unregister("goal");
    if let Some(mut previous) = agent.inner.goal_queue.lock().take() {
        previous.driver.stop();
    }
}

/// 插件开关变更(不重绑线程)时的同步入口:对当前前台线程按新配置接线或撤除。
pub fn sync_goal_queue(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    let Some(thread) = agent.inner.thread.lock().clone() else {
        return;
    };
    let Some(sid) = agent.bound_session_id() else {
        return;
    };
    wire_goal_queue(agent, &thread, sid, cfg);
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_tools::ToolSource;

    fn isolated_agent() -> MinimalAgent {
        MinimalAgent::new_empty_isolated()
    }

    fn goal_queue_cfg(enabled: bool) -> zhuye_config::ZhuyeConfig {
        zhuye_config::load_from_str(if enabled {
            "[plugins]\nenabled_plugins = [\"goal-queue\"]\n"
        } else {
            "[plugins]\n"
        })
        .unwrap()
    }

    /// 记忆与偏好工具随会话装配注册:Runtime 来源(套权限 floor)。
    #[test]
    fn memory_tools_follow_exec_registration() {
        let _agent = isolated_agent();
        let workspace = tempfile::tempdir().unwrap();
        let registry: zhuye_llm::SharedModelRegistry = Arc::new(zhuye_llm::ModelRegistry::new());
        let (out, _) = super::super::session_deps::bootstrap_session_m4(
            workspace.path(),
            "default",
            "stub/test",
            &registry,
            ThreadId::new(),
            &zhuye_config::ZhuyeConfig::default(),
            None,
        );
        let tools = Arc::new(ToolRegistry::new());
        register_memory_tools(&tools, &out, "default", ThreadId::new());
        let sources = tools.list_with_source();
        for name in ["memory", "preference"] {
            assert!(
                sources.contains(&(name.to_string(), ToolSource::Runtime)),
                "{name} 应以 runtime 来源注册: {sources:?}"
            );
        }
    }

    /// cron 工具以 Builtin 来源注册,持有同一份调度器。
    #[test]
    fn cron_tool_is_builtin() {
        let scheduler = Arc::new(zhuye_stream::CronScheduler::new(None, ThreadId::new()));
        let tools = Arc::new(ToolRegistry::new());
        register_cron_tool(&tools, scheduler);
        assert_eq!(
            tools.list_with_source(),
            vec![("cron".to_string(), ToolSource::Builtin)]
        );
    }

    /// 完整安装 + 绑定路径回归:install 后注册表可见 `cron`(Builtin),
    /// goal-queue 默认关闭时 `queue` / `goal` 不出现;绑定真实会话(rebind)
    /// 后 `memory` / `preference`(Runtime 来源)随会话装配在册 —— 这五个
    /// exec 专属工具自此在桌面「模型真的能用」。
    ///
    /// `bind_session` 会按会话 meta 切换**进程级**工作区:与 bind 域测试
    /// 同款全程持有工作区测试锁串行化,并用当前工作区写 meta + 结束恢复,
    /// 不给并发测试留 unassigned 态(CI ubuntu 实测的竞态根因)。
    #[tokio::test]
    async fn install_and_bind_expose_exec_only_tools() {
        use zhuye_protocol::{RolloutRecord, RolloutRecorder as _, ThreadId};

        let _ws_lock = crate::workspace_state::tests::lock_workspace_for_test_async().await;
        let prev_ws = crate::workspace_state::WorkspaceState::get();

        let agent = isolated_agent();
        agent.install_agent_thread().await;
        // 占位阶段(sid = None):cron 已在册,memory / preference 随真实
        // 会话装配,goal-queue 默认关闭。
        let sources = agent.tools().list_with_source();
        assert!(
            sources.contains(&("cron".to_string(), ToolSource::Builtin)),
            "cron 应以 builtin 来源在册"
        );
        assert!(
            agent.tools().get("queue").is_none() && agent.tools().get("goal").is_none(),
            "goal-queue 默认关闭时不得注册 queue / goal"
        );

        // 绑定一个真实会话(services::sessions::bind 同款:先写 SessionMeta)。
        // meta 带当前工作区 → bind 命中 same_path 短路,不切全局态。
        let base = crate::session_replay::sessions_base().expect("隔离 sessions 目录");
        let sid = ThreadId::new();
        let writer = zhuye_rollout::JsonlRolloutWriter::new(base, sid);
        writer
            .record(RolloutRecord::SessionMeta {
                parent_session_id: None,
                session_id: sid,
                model: "stub/test".into(),
                started_at: chrono::Utc::now(),
                workspace: Some(agent.workspace().display().to_string()),
            })
            .await
            .expect("写入会话 meta");
        crate::services::sessions::bind_session(&agent, sid)
            .await
            .expect("绑定会话");

        let sources = agent.tools().list_with_source();
        for name in ["memory", "preference"] {
            assert!(
                sources.contains(&(name.to_string(), ToolSource::Runtime)),
                "绑定后 {name} 应以 runtime 来源在册: {sources:?}"
            );
        }

        if let Some(prev) = prev_ws {
            crate::workspace_state::WorkspaceState::set(prev);
        }
    }

    /// `queue` / `goal` 随 goal-queue 插件门接线与撤除;同一会话重复接线不
    /// 重复替换,换会话后接线跟到新会话。
    #[tokio::test]
    async fn goal_queue_tools_follow_plugin_gate_and_session() {
        let agent = isolated_agent();
        agent.install_agent_thread().await;
        let thread = agent.inner.thread.lock().clone().expect("占位线程已安装");
        let first = ThreadId::new();
        let second = ThreadId::new();

        wire_goal_queue(&agent, &thread, first, &goal_queue_cfg(false));
        assert!(agent.tools().get("queue").is_none() && agent.tools().get("goal").is_none());
        assert!(agent.inner.goal_queue.lock().is_none());

        wire_goal_queue(&agent, &thread, first, &goal_queue_cfg(true));
        assert!(agent.tools().get("queue").is_some() && agent.tools().get("goal").is_some());
        assert_eq!(
            agent.inner.goal_queue.lock().as_ref().map(|w| w.thread_id),
            Some(first)
        );

        // 同一会话再次构造:保持已接线的那份(driver 不重启)。
        let before = agent.inner.goal_queue.lock().as_ref().map(|w| w.thread_id);
        wire_goal_queue(&agent, &thread, first, &goal_queue_cfg(true));
        assert_eq!(
            agent.inner.goal_queue.lock().as_ref().map(|w| w.thread_id),
            before
        );

        wire_goal_queue(&agent, &thread, second, &goal_queue_cfg(true));
        assert_eq!(
            agent.inner.goal_queue.lock().as_ref().map(|w| w.thread_id),
            Some(second)
        );

        wire_goal_queue(&agent, &thread, second, &goal_queue_cfg(false));
        assert!(agent.tools().get("queue").is_none() && agent.tools().get("goal").is_none());
        assert!(agent.inner.goal_queue.lock().is_none());
    }
}
