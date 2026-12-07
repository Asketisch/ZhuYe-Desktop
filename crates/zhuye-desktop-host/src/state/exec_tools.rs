//! exec 专属工具的桌面注册 —— `memory` / `preference` / `cron` / `queue` / `goal`。
//!
//! 这五个工具已下沉到 `zhuye-session`(headless / 库门面 / 桌面三方共用的
//! 装配单源,`zhuye-exec` 仅重导出);本模块按 headless 的注册口径把它们
//! 接到桌面共享工具表,不复制工具逻辑:
//! - `memory` / `preference`:随会话装配(`M4BootstrapOutput` 的记忆栈与
//!   偏好库路径),Runtime 来源,套权限 floor;
//! - `cron`:Builtin 来源,绑定 agent 级 cron 调度器;
//! - `queue` / `goal`:仅当 bundled 插件 `goal-queue` 启用,Builtin 来源,
//!   事件驱动队列 driver(runtime 层 `zhuye-session::start_queue_driver`,
//!   无跨层探针、无轮询)句柄存进 agent(换会话或停用插件时收尾)。

use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_protocol::ThreadId;
use zhuye_stream::QueueScheduler;
use zhuye_tools::ToolRegistry;

use super::MinimalAgent;

/// 已接线的 goal-queue:会话 id 用于识别「同一会话已接线」(不重复起
/// driver),driver 句柄在换会话或停用插件时收尾。
pub(crate) struct GoalQueueWiring {
    thread_id: ThreadId,
    driver: zhuye_stream::QueueDriverHandle,
}

/// 注册会话级记忆工具:`memory`(list / read / write / remove)与
/// `preference`(observe / list)。与 exec headless 同款 —— 直接走
/// `zhuye-session::extensions` 的注册单源(Runtime 来源,权限 floor +
/// 工具定义扫描),`memory` 的审计记录定位到本会话的 rollout。
pub fn register_memory_tools(
    tools: &Arc<ToolRegistry>,
    out: &zhuye_session::M4BootstrapOutput,
    agent_name: &str,
    thread_id: ThreadId,
) {
    zhuye_session::register_session_m4_tools(
        tools,
        out,
        agent_name,
        thread_id,
        Some(zhuye_rollout::path::default_base().as_path()),
    );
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

/// 按会话线程建队列调度器:纯持久化 FIFO 存储(与上游 `wire_goal_queue_plugin`
/// 同款 —— 不再挂 TurnSubmitter / GoalProbe,出队提交由 runtime 层 driver 直持线程)。
fn queue_scheduler(thread: &Arc<AgentThread>, sid: ThreadId) -> Arc<QueueScheduler> {
    let mut scheduler = QueueScheduler::new(Some(thread.submission_sender()), sid);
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
    // 事件驱动队列 + 目标多轮 driver(runtime 层单源):TurnComplete 到达即读
    // `AgentConfig.goal` 槽内已回合内结清的控制器状态,无跨层探针、无 150ms 轮询。
    // 句柄存进 agent,换会话或停用插件时收尾。
    let driver = zhuye_session::start_queue_driver(
        scheduler,
        Arc::clone(thread),
        thread.config().goal.clone(),
        2,
        thread.cancel_token().clone(),
    );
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
    let Some(thread) = agent.current_thread() else {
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
    }

    /// `queue` / `goal` 随 goal-queue 插件门接线与撤除;同一会话重复接线不
    /// 重复替换,换会话后接线跟到新会话。
    #[tokio::test]
    async fn goal_queue_tools_follow_plugin_gate_and_session() {
        let agent = isolated_agent();
        agent.install_agent_thread().await;
        let thread = agent.current_thread().expect("占位线程已安装");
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
