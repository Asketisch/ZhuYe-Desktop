//! `install_agent_thread` —— 二段构造的第二阶段。
//!
//! 必须跑在 tokio runtime 上下文(Tauri setup 闭包内或后续被
//! `tauri::async_runtime::spawn` 推迟的 task 内),因为 `AgentThread::new`
//! 内部立即 `tokio::spawn(submission_loop(...))`。
//!
//! v1.x 重构:registry / thread 构造全走 `state::thread_factory`,本文件
//! 只负责拼装 + 安装 forwarder / cron / MCP-LSP bootstrap。

use std::sync::Arc;

use zhuye_tools::ToolRegistry;

use crate::state::MinimalAgent;

/// 第二阶段:在 Tauri setup 闭包内调用,真构造 AgentThread + 启动 forwarder。
///
/// ## 重要
///
/// `AgentThread::new` 内部立即 `tokio::spawn(submission_loop(...))`,
/// 必须跑在 tokio runtime 上下文。Tauri `setup` 闭包运行时 Tauri 已经
/// 初始化了它的 async_runtime,这一步安全。
///
/// 本函数是 `async` 的 —— model spec 的解析可能要打 provider 的模型清单
/// 端点(`model = "free"` 这类动态值),那是网络 I/O。
pub async fn install_agent_thread(agent: &MinimalAgent) {
    struct InstallDoneGuard<'a>(&'a MinimalAgent);
    impl Drop for InstallDoneGuard<'_> {
        fn drop(&mut self) {
            let _ = self.0.inner.install_ready.send(true);
        }
    }
    let _install_done_guard = InstallDoneGuard(agent);

    // 0. 启动首轮幂等预装随安装包分发的内置插件（存在时才写入，不覆盖用户后续升降级或卸载）。
    if let Err(err) = crate::services::plugins::seed_bundled_plugins_for_agent(agent).await {
        tracing::warn!(error = %err.msg, "随包内置插件首次启动预装失败（跳过不阻塞启动）");
    }

    // 1. 读 cfg 快照。
    let cfg_snapshot = agent.inner.cfg.read().clone();
    let workspace = agent.workspace();
    let activity_enabled = cfg_snapshot
        .telemetry
        .as_ref()
        .is_none_or(|section| section.activity_enabled());

    // 2. 注册内置工具到共享 registry(MCP/LSP 后续也注册进来)。
    let tools = agent.inner.tools.clone();
    let (max_questions, max_options, gates) = builtin_tool_registration_inputs(&cfg_snapshot);
    register_builtin_tools(&tools, max_questions, max_options, gates);
    // 2a. 任务工具 —— GUI 里有任务板,agent 也得能驱动它(此前只有 GUI 侧
    //     的 CRUD,agent 既看不到也改不了任务)。
    crate::state::subagents::register_task_tools(&tools, agent.task_manager());
    // 2a-browser. 原生浏览器工具与 URL 安全策略同步（零子进程 MCP 中转）。
    crate::browser_backend::agent_tools::register_native_browser_tools(&tools, agent);
    agent.browser_actuator().sync_policy(&cfg_snapshot).await;
    // 2b. 提示注入守卫（须在构造线程 / 注册 MCP 与插件外部工具之前落位）。
    crate::state::prompt_guard::sync(agent, &cfg_snapshot);

    // 3. 构造 ModelRegistry(provider / degraded 两分支)。
    //    注意:registry **先不发布**到 inner —— 步骤 3c 的 model spec 解析
    //    可能要打 provider 的模型清单端点(最长 ~20s)。这段窗口里
    //    `model_registry_ready()` 必须保持 false,否则前端发来的 bind 命令
    //    会用「还没解析的」model spec 构造线程(动态值场景 = 占位串)。
    let registry = super::thread_factory::build_registry(&cfg_snapshot);

    // 3a. coding plan 配额追踪器:config 声明了 quota 的 credential 才会
    //     构建(Some);全无声明 → None(与 headless 行为对齐)。
    crate::state::quota::install_quota_tracker(agent, &cfg_snapshot);

    // 3b. 解析 model spec —— **必须**在 registry 建好之后:`model = "free"`
    //     这类动态值要从 provider 的模型清单里挑(清单来源就是 registry),
    //     解析要打网络。解析失败 → 降级原因如实上报,model 落 `stub/test`
    //     —— 绝不落占位串 `"provider/free"`:那是发给 provider 的假模型名,
    //     表现为难诊断的「模型不存在」。
    zhuye_config::model_discovery::clear_catalog_cache();
    let (resolved_spec, discovery_error) =
        super::model_spec::resolve_model_spec_with_discovery(&cfg_snapshot, &registry).await;
    let model_spec = resolved_spec.unwrap_or_else(|| "stub/test".to_string());
    // 上下文窗口覆盖表按最终模型重灌(`build_registry` 只用静态 spec 灌过表,
    // `model = "free"` 解析出的真实 id 需要重新键入)。
    super::model_spec::sync_context_window_overrides(&cfg_snapshot, &model_spec);
    *agent.inner.model_spec.write() = model_spec.clone();
    *agent.inner.pending_model_discovery_error.lock() = discovery_error.clone();
    *agent.inner.degraded_reason.lock() =
        super::model_spec::compute_degraded_reason(&cfg_snapshot).or(discovery_error);
    // 3c. 解析完成后再发布 registry —— bind 命令在这之前一律拒绝。
    *agent.inner.model_registry.lock() = Some(registry);

    // 4. 构造占位 AgentThread(sid = None,不挂 recorder / 不固定 id)。
    //    占位 thread 给首条消息前的 health-check / 状态命令兜底;
    //    `zhuye_bind_session` 会触发 rebind 把它换成带 recorder 的真 thread。
    let thread = match super::thread_factory::construct_thread(agent, None, vec![], None) {
        Ok(thread) => thread,
        Err(error) => {
            let message = format!("failed to construct agent thread: {error:#}");
            tracing::error!("{message}");
            *agent.inner.degraded_reason.lock() = Some(message);
            *agent.inner.model_registry.lock() = None;
            return;
        }
    };
    // 5. 写回 inner(共享 registry 已在步骤 3d 记入 inner,rebind 复用)。
    agent.sessions().install_placeholder_thread(thread.clone());
    *agent.inner.task_hook_target.write() = Some(thread.hook_engine());
    // 核心 registry 与占位线程均已就绪，放行正在等待首条消息绑定的前端请求。
    let _ = agent.inner.install_ready.send(true);

    // 6. 启动会话事件转发器(占位线程无会话归属,sid=None:非前台事件丢弃)。
    agent.sessions().start_forwarder(agent, None);

    // 6a. 启动 Activity logger 订阅:独立 broadcast receiver
    //     把每个 Event 映射成 ActivityEvent 写入本地 timeline,与 forwarder
    //     互不阻塞。
    if activity_enabled {
        crate::state::activity::subscribe_activity_logger(agent);
    }

    // 6a-2. 启动 side-channel 终态补发:引擎 driver 的 Done / Cancelled /
    //     Error 只推进 registry,不发协议事件;桌面端订阅进程级共享
    //     registry 的广播,把终态映射回事件通道,前端才能
    //     实时感知旁路 agent 完成(而非等下一次快照查询)。
    if let Some(sink) = agent.platform_sink() {
        agent.spawn_side_channel_forwarder(sink);
    }

    // 6b. 注入 Cron 调度器 + 启动后台 driver。
    //
    // v1.x 修复:此前 `let _driver_handle = driver.start(30)` 立即 drop
    // 句柄 → driver 任务被 abort → cron 永不触发。现在把句柄存到
    // `inner.cron_driver`,rebind_session 时 stop 旧 driver + 换 sender
    // 后重启,保持 jobs Arc 不变。
    let cron_sender = thread.submission_sender();
    if let Some(mut previous) = agent.inner.cron_driver.lock().take() {
        previous.stop();
    }
    let (scheduler, driver_handle) = agent.spawn_cron_scheduler(cron_sender);
    *agent.inner.cron_scheduler.write() = Some(scheduler);
    *agent.inner.cron_driver.lock() = Some(driver_handle);
    // 模型侧 `cron` 工具绑定同一份调度器(headless 同款)。
    super::exec_tools::register_cron_tool(
        &agent.inner.tools,
        Arc::new(
            agent
                .inner
                .cron_scheduler
                .read()
                .clone()
                .expect("cron scheduler just stored"),
        ),
    );

    // 6c. Autopilot 驱动共享配置/历史管理器；每次 tick 读取当前线程，
    // 会话 rebind 后无需重启即可改投新 submission sender。
    if let Some(mut previous) = agent.inner.autopilot_driver.lock().take() {
        previous.stop();
    }
    let autopilot_driver = crate::state::autopilot::spawn_autopilot_driver(agent);
    *agent.inner.autopilot_driver.lock() = Some(autopilot_driver);

    // 6d. smart-switch 主动配额轮询调度器（仅在 smart-switch 启用且声明 quota 时运行）。
    crate::state::quota::smart_switch::sync_smart_switch_with_cfg(agent, &cfg_snapshot);

    // 7. MCP / LSP bootstrap—— 读 cfg 的 [mcp_servers]/[lsp_servers],
    //    启动 server + 注册 tool。lifecycle event 经 session broadcast 推前端。
    //    在 async runtime 里跑(bootstrap 内部 tokio::spawn + 网络 I/O)。
    // MCP 保持安装即启动;LSP 改为按工作区手动开启(见 commands/lsp.rs):
    // 默认不注册 `lsp` tool、不起 server,避免多项目同时撑起多份语言
    // 服务拖累系统。前端在用户开启后调 `zhuye_lsp_set_enabled`。
    {
        // 与设置命令串行化，发布 manager 后才允许后台启动或修改配置。
        let _config = agent.inner.config_write_lock.lock().await;
        let current_cfg = agent.inner.cfg.read().clone();
        let (manager, invoked_tx) =
            crate::mcp::bootstrap_mcp(agent, &current_cfg, tools.clone(), agent.global_event_tx())
                .await;
        *agent.inner.mcp_manager.lock() = Some(manager.clone());
        *agent.inner.mcp_invoked_tx.lock() = Some(invoked_tx);
        tools.register(Arc::new(zhuye_mcp::ListMcpResourcesTool::new(
            manager.clone(),
        )));
        tools.register(Arc::new(zhuye_mcp::ReadMcpResourceTool::new(
            manager.clone(),
        )));
        tools.register(Arc::new(zhuye_mcp::ListMcpPromptsTool::new(
            manager.clone(),
        )));
        tools.register(Arc::new(zhuye_mcp::GetMcpPromptTool::new(manager)));
    }

    // 8. 后台记忆整理:agent 生命周期一个任务,按前台工作区定期合并 MEMORY.md。
    super::memory_consolidation::spawn_memory_consolidation(agent);

    // 9. 初始化推送受控浏览器快照，使前端 Store 启动即与磁盘 CEF 状态对齐。
    if let Some(sink) = agent.platform_sink() {
        sink.emit_browser_state(crate::browser_backend::workbench_snapshot(agent).await);
    }

    tracing::info!(
        "[zhuye-gui] AgentThread installed (model={}, workspace={}, degraded={})",
        model_spec,
        workspace.display(),
        agent.inner.degraded_reason.lock().is_some()
    );
}

/// 与上游运行时共用内置工具清单，AST 实现由桌面侧注入。
/// `gates` 为门控型 bundled 插件工具门(默认全开,见 `BundledToolGates::all_on`)。
pub(crate) fn register_builtin_tools(
    tools: &Arc<ToolRegistry>,
    max_questions: Option<u32>,
    max_options: Option<u8>,
    gates: zhuye_tools::BundledToolGates,
) {
    zhuye_tools::register_builtin_tools_with_gates(
        tools,
        max_questions,
        Arc::new(zhuye_ast::AstTool::new()),
        gates,
    );
    if let Some(max_opt) = max_options {
        tools.register(Arc::new(zhuye_tools::builtins::AskUserQuestionTool {
            max_questions: max_questions.unwrap_or(4).clamp(1, 4) as u8,
            max_options: max_opt.clamp(1, 4),
        }));
    }
}

/// 内置工具注册入参:线程构造期读取的 `[ask_user_question]` 题数/选项上限与门控型
/// bundled 插件工具门(web_search / notebook_edit 按插件状态决定是否注册
/// —— 与 exec headless / lib facade 同一判定源
/// `zhuye_plugin::bundled_tool_gates`,关闭走 `[plugins].disabled_plugins`;
/// web_search 额外按 API key 门控：没有 `[web_search].api_key`（且进程
/// `BRAVE_API_KEY` 也缺）时不注册，避免模型看到不可用的工具）。
pub(crate) fn builtin_tool_registration_inputs(
    cfg_snapshot: &zhuye_config::ZhuyeConfig,
) -> (Option<u32>, Option<u8>, zhuye_tools::BundledToolGates) {
    let resolved_uq = cfg_snapshot
        .ask_user_question
        .as_ref()
        .and_then(|section| section.resolved());
    let max_questions = resolved_uq.as_ref().map(|r| u32::from(r.max_questions));
    let max_options = resolved_uq.map(|r| r.max_options);
    let mut gates = zhuye_plugin::bundled_tool_gates_with_profile(
        cfg_snapshot.plugins.profile,
        &cfg_snapshot.plugins.enabled_plugins,
        &cfg_snapshot.plugins.disabled_plugins,
    );
    gates.web_search = gates.web_search && crate::state::web_search::key_configured(cfg_snapshot);
    (max_questions, max_options, gates)
}

/// `[ask_user_question]` 段热重载:按最新配置重注册内置工具面。
///
/// `max_questions` / `max_options` 在注册期定型,此前只在 install 跑一次。
/// 内置工具无状态、运行时按名即时查找,整面重注册与 install 步骤 2 等价。
pub(crate) fn resync_builtin_tools_on_config_reload(agent: &MinimalAgent) {
    let cfg_snapshot = agent.inner.cfg.read().clone();
    let (max_questions, max_options, gates) = builtin_tool_registration_inputs(&cfg_snapshot);
    register_builtin_tools(
        &agent.inner.tools.clone(),
        max_questions,
        max_options,
        gates,
    );
    tracing::info!("[zhuye-gui] builtin tools re-registered after [ask_user_question] reload");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MinimalAgent;

    #[tokio::test]
    async fn register_builtin_tools_populates_registry() {
        let tools = Arc::new(ToolRegistry::new());
        register_builtin_tools(
            &tools,
            Some(2),
            None,
            zhuye_tools::BundledToolGates::all_on(),
        );
        let names = tools.list();
        assert_eq!(names.len(), zhuye_tools::BUILTIN_TOOL_COUNT);
        let question = serde_json::json!({
            "header": "Probe", "question": "Choose?", "multi_select": false,
            "options": [{ "label": "A", "description": "a" }, { "label": "B", "description": "b" }]
        });
        let error = tools
            .get("ask_user_question")
            .unwrap()
            .execute(
                zhuye_tools::ToolContext::for_workspace(std::env::temp_dir()),
                serde_json::json!({ "questions": [question.clone(), question.clone(), question] }),
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("too many questions"), "{error}");
        for expected in [
            "bash",
            "read",
            "write",
            "edit",
            "delete_file",
            "grep",
            "glob",
            "notebook_edit",
            "EnterWorktree",
            "ExitWorktree",
            "web_fetch",
            "web_search",
            "tool_search",
            "ask_user_question",
            "ask_user",
            "request_human_input",
            "background_status",
            "ast",
        ] {
            assert!(
                names.contains(&expected.to_string()),
                "missing tool: {expected}"
            );
        }
        for plugin_owned in ["EnterPlanMode", "ExitPlanMode", "PlanWrite"] {
            assert!(
                !names.contains(&plugin_owned.to_string()),
                "plan-mode 工具不应再走核心 builtin 静态注册: {plugin_owned}"
            );
        }
    }

    /// 门控全关时 web_search / notebook_edit 不进注册表(其余工具不受影响),
    /// 与上游 `bundled_tool_gates(&[], &["web-search", "notebook"])` 同口径。
    #[tokio::test]
    async fn register_builtin_tools_respects_gates() {
        let gates = zhuye_tools::BundledToolGates::new();
        let tools = Arc::new(ToolRegistry::new());
        register_builtin_tools(&tools, None, None, gates);
        let names = tools.list();
        assert_eq!(names.len(), zhuye_tools::UNGATED_BUILTIN_TOOL_COUNT);
        assert!(!names.contains(&"web_search".to_string()));
        assert!(!names.contains(&"notebook_edit".to_string()));
        // 无门控项仍在:bash / tool_search 等代表样本。
        assert!(names.contains(&"bash".to_string()));
        assert!(names.contains(&"tool_search".to_string()));
    }

    /// 任务工具必须注册 —— GUI 里有任务板,agent 也得能驱动它。
    ///
    /// 此前桌面端只注册 15 个基础工具,任务工具**缺失** → GUI 建的 task
    /// agent 既看不到也改不了(CLI 侧经 `zhuye_task::register_task_tools`
    /// 注册)。
    #[test]
    fn task_tools_are_registered() {
        use std::sync::Arc;
        use zhuye_task::{InMemoryTaskStore, InMemoryTeamStore, TaskManager};

        let tools = Arc::new(ToolRegistry::new());
        let mgr = Arc::new(TaskManager::new(
            Arc::new(InMemoryTaskStore::new()),
            Arc::new(InMemoryTeamStore::new()),
        ));
        crate::state::subagents::register_task_tools(&tools, mgr);
        let names = tools.list();
        for expected in [
            "TaskCreate",
            "TaskGet",
            "TaskUpdate",
            "TaskList",
            "TaskStop",
            "TaskOutput",
        ] {
            assert!(
                names.contains(&expected.to_string()),
                "missing task tool: {expected}"
            );
        }
    }

    /// install_agent_thread 必须在 tokio runtime 上下文里调用,
    /// 否则 AgentThread 内部 tokio::spawn 会 panic。
    /// 这里用 tokio::test 验证 install 后状态翻转 + tools 注册数正确。
    #[tokio::test]
    async fn install_populates_state() {
        let agent = MinimalAgent::new_empty();
        // 初始:thread 未安装,model_spec 为 stub。
        assert!(!agent.agent_status().ready);
        assert_eq!(agent.model_spec(), "stub/test");

        // install:读真实 cfg + 注册 15 个内置工具 + 启动 session forwarder。
        // 注意:install 内部会 tauri::async_runtime::spawn MCP bootstrap,
        // 但 tauri::async_runtime::spawn 在 tokio::test runtime 里会复用当前
        // runtime(若 tauri 未单独 init),这里仅验证同步可见状态。
        // 若 MCP bootstrap 网络失败,不影响 install 返回(已被 spawn 隔离)。
        agent.install_agent_thread().await;

        // ready 翻转为 true。
        let status = agent.agent_status();
        assert!(status.ready, "after install: ready must be true");

        // tools:15 个 builtin(若 cfg 有 provider) 或 16 个(+EchoTool 降级)。
        let tool_count = agent.tools().list().len();
        assert!(
            tool_count >= 15,
            "must register at least 15 builtin tools, got {tool_count}"
        );

        // model_spec 不再是 stub(若有 provider);若 cfg 无 provider 则仍是 stub。
        let model = agent.model_spec();
        assert!(
            !model.is_empty(),
            "model_spec must be non-empty after install"
        );

        // interrupt 幂等:install 后调用不应 panic。
        let _ = agent.interrupt().await;
    }

    /// v1.x:install 必须建立 `model_registry`(构造 AgentThread 复用),
    /// 并初始化 `cron_driver` 句柄(否则 cron 永不触发)。
    #[tokio::test]
    async fn install_populates_registry_and_cron_handle() {
        let agent = MinimalAgent::new_empty();
        assert!(!agent.model_registry_ready(), "registry 预置 None");
        agent.install_agent_thread().await;
        assert!(agent.model_registry_ready(), "registry 已建");

        // cron_driver 句柄已存(不是 None),否则 cron 任务被立即 abort。
        let handle = agent.inner.cron_driver.lock();
        assert!(
            handle.is_some(),
            "cron_driver 必须保存驱动句柄,否则 cron 永不触发"
        );
    }

    #[tokio::test]
    async fn restarting_cron_preserves_job_identity_and_disabled_state() {
        let agent = MinimalAgent::new_empty();
        agent.install_agent_thread().await;
        // HOME 隔离:预置一个 store 指向临时目录的 scheduler,让下面的
        // spawn 走 existing 分支 —— 否则会读真实 `~/.zhuye/cron/`,
        // 机器上有历史任务时本断言(restarted 只含本用例 1 条)必假失败。
        let tmp = tempfile::tempdir().unwrap();
        let isolated =
            zhuye_stream::cron::CronScheduler::new(None, zhuye_protocol::ThreadId::new())
                .with_store(tmp.path().join("cron").join("schedules.json"));
        *agent.inner.cron_scheduler.write() = Some(isolated);
        let old = agent.cron_scheduler().unwrap();
        let job = old
            .create("0 9 * * *", "test", Some("probe".into()))
            .unwrap();
        let disabled = old.update(&job.id, None, None, None, Some(false)).unwrap();
        let (sender, _receiver) = tokio::sync::mpsc::channel(1);
        let (restarted, _driver) = agent.spawn_cron_scheduler(sender);
        let restored = restarted
            .get(&job.id)
            .expect("job identity must be preserved");
        assert!(!restored.enabled);
        assert_eq!(restored.created_at, disabled.created_at);
        assert_eq!(restored.next_fire, disabled.next_fire);
        assert_eq!(restarted.list().len(), 1);
    }
}
