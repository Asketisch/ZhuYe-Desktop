//! `construct_thread` —— 把 install 与 rebind 共享的 AgentThread 构造路径
//! 抽到一处,避免两份分叉的 registry/thread 构造逻辑各自漂移。
//!
//! 调用方:
//! - `state/install.rs::install_agent_thread`:首次构造,`sid = None`,
//!   `preload = []`(走随机 session_id 的占位 thread,供 `zhuye_bind_session`
//!   重建前作为兜底)。
//! - `state/rebind.rs::rebind_session`:每次切换会话,`sid = Some(...)`,
//!   `preload` 由 `records_to_preload` 从 rollout replay 算出。
//!
//! 持久化:recorder 绑定的 base 目录与 `commands/sessions.rs::sessions_base`
//! 一致(都是 `zhuye_rollout::path::default_base()`),保证 record 与
//! replay 同源 —— 这是为什么我们替换了原 `dirs::home_dir().join(...)` 的
//! 直接拼装。
//!
//! 会话级依赖(telemetry sink / `M4Deps` / coordinator)的装配住在
//! [`super::session_deps`];`ZhuyeConfig → AgentConfig` 的治理映射与上游
//! `zhuye_session::apply_zhuye_config` 逐项同源。

use std::sync::Arc;

use tracing::warn;
use zhuye_core::{AgentConfig, AgentThread};
use zhuye_llm::{ChatMessage, ModelRegistry, SharedModelRegistry};
use zhuye_protocol::{PermissionMode, ThreadId};

use super::MinimalAgent;
use super::sandbox_writable::merged_sandbox_writable;
use super::session_deps::{
    apply_coordinator_mode, bootstrap_session_m4, bootstrap_side_channel_m4, build_telemetry_sink,
};

/// 构造共享 `ModelRegistry`。逻辑原 `install.rs:47-70` 整体搬过来:
/// 模型组配置齐 → `cfg.to_registry()`;否则降级到空 registry,
/// 让命令层不依赖 API key 也能启动(但实际 chat 跑不动)。
pub fn build_registry(cfg_snapshot: &zhuye_config::ZhuyeConfig) -> SharedModelRegistry {
    let has_group = cfg_snapshot.active_group().is_some();
    if has_group {
        match cfg_snapshot.to_registry() {
            Ok(r) => Arc::new(r),
            Err(e) => {
                warn!(
                    "[zhuye-gui] to_registry failed ({}); falling back to empty registry",
                    e
                );
                Arc::new(ModelRegistry::new())
            }
        }
    } else {
        warn!(
            "[zhuye-gui] no model group configured (declare a [[model_group]] or set \
             OPENAI_API_KEY / ANTHROPIC_API_KEY); running in degraded mode"
        );
        Arc::new(ModelRegistry::new())
    }
}

/// 构造 `AgentThread`,把 recorder / session_id / preload 一并接进 config。
///
/// `sid == None` 时不挂 recorder 也不固定 id —— 这是 install 阶段的占位
/// thread,首条 submission 触发 `zhuye_bind_session` 后再换为带 recorder
/// 的真 thread。
///
/// `initial_mode`:会话级 PermissionMode 的恢复入口(v1.x 会话绑定)。
/// rebind 历史会话时由 JSONL 审计轨迹末次 `PermissionModeChanged` 得出,
/// 使模式随会话而非随进程;install 占位 thread 传 `None`(默认 Auto)。
pub fn construct_thread(
    agent: &MinimalAgent,
    sid: Option<ThreadId>,
    preload: Vec<ChatMessage>,
    initial_mode: Option<PermissionMode>,
) -> anyhow::Result<Arc<AgentThread>> {
    let cfg_snapshot = agent.inner.cfg.read().clone();
    // model spec 用 **已解析** 的值(安装 / 热重载时写入 `inner.model_spec`)。
    //
    // 此前这里重新跑同步的 `resolve_model_spec_with_fallback` —— 对
    // `model = "free"` 这类动态值只会拿到**占位串** `"<组id>/free"`,
    // 它会被 routing 的 main slot 当成真模型发给模型组(表现为「模型
    // 不存在」)。动态值的解析在安装 / 热重载阶段完成(要打模型组的
    // 模型清单端点),这里只消费结果。
    let model_spec = agent.inner.model_spec.read().clone();
    let registry = agent
        .inner
        .model_registry
        .lock()
        .clone()
        .expect("model_registry 必须在 install 阶段已建");

    // 输出脱敏读 `[sanitize]` 段(上游 `build_sanitizer` 单源):未配置即默认
    // 规则,`enabled = false` 关闭,`extra_patterns` / `disable_default_patterns`
    // / `marker` / `pii` 随配置生效;正则解析失败 warn 并回退默认规则。
    // 此前恒用 `with_defaults()`,设置页「输出敏感信息脱敏」开关是死的。
    let sanitizer = zhuye_session::build_sanitizer(cfg_snapshot.sanitize.as_ref());
    let (prompt_guard, guard_stats) = super::prompt_guard::sync(agent, &cfg_snapshot);
    let policy = Arc::new(cfg_snapshot.routing_policy_with(&model_spec));
    let effort_model_routes = cfg_snapshot.effort_model_routes();
    // web_search 工具级 env:`[web_search].api_key` → BRAVE_API_KEY
    // (与 CLI headless 同口径)。此前桌面只注册工具、不注入 key ——
    // 配了 key 的 web_search 调用仍会报"未配置"。
    let tool_env = super::web_search::tool_env(&cfg_snapshot);
    // 内置 hook(verification / test_runner / search_budget / plan_completion)
    // 采用**显式启用**语义:`[hooks]` 未配置时一个都不挂,与 headless serve
    // 的 hooks_explicit_only 同一原则。此前默认全开,verification Stop hook
    // 会对每个 turn 跑 `cargo test`,无 toolchain 环境注入假失败并否决完成,
    // 纯问候也被迫连答数轮。需要 hook 的用户在 config 显式写
    // `[hooks] enabled = [...]`(或对应子段)。
    let mut hooks_cfg = zhuye_hooks::config::HooksConfig::from_zhuye_section(&cfg_snapshot.hooks);
    if hooks_cfg.enabled.is_none() {
        hooks_cfg.enabled = Some(Vec::new());
    }
    // verify-hooks 门控插件(默认关):插件启用 = 显式启用 verification /
    // test_runner 两个内置 hook,与 exec headless / lib facade 同一判定源
    // (`zhuye_plugin::bundled_plugin_enabled`;config [hooks] 显式列出是
    // 另一条路径,两者并存)。注入在 explicit-only 收紧之后,语义同上游。
    // hook engine 随线程构造 —— 改插件启用状态后下次会话切换生效。
    if zhuye_plugin::bundled_plugin_enabled(
        "verify-hooks",
        &cfg_snapshot.plugins.enabled_plugins,
        &cfg_snapshot.plugins.disabled_plugins,
    ) {
        hooks_cfg.enable_hook_names(&["verification", "test_runner"]);
    }
    let hook_engine: Arc<zhuye_hooks::HookEngine> = Arc::new(hooks_cfg.build_engine());
    let rbe_section = cfg_snapshot.hooks.read_before_edit.as_ref();
    let (_rbe_state, rbe_hook) = zhuye_hooks::builtins::build_read_before_edit(
        rbe_section.and_then(|s| s.enabled),
        rbe_section.and_then(|s| s.mtime_drift_tolerance_ms),
    );
    hook_engine.register(rbe_hook);
    agent.inner.hook_store.apply_disabled(&hook_engine)?;
    // v1.x 修复:无条件注册 PlanModeGate(GUI 的 Plan 只读边界)。
    // 此前 GUI 从不注册该 gate,Plan 模式只读性只靠 pre_loop 的 write/edit
    // 裁剪 + 审批层 —— bash 写命令 / ast replace / MCP 写类工具可被审批
    // 策略(auto_approve / full_access / yolo)或用户一键放行,queue 的
    // plan_safe_bash 免审批短路还建立在「gate 已分级」的错误前提上。
    // 与 CLI headless(无条件注册)对齐;gate 按当前 mode 判定,非 Plan
    // 会话零副作用。rebind 恢复 Plan 模式的会话由此同样受保护。
    hook_engine.register(zhuye_hooks::builtins::PlanModeGate::default_mode());

    // v1.x:首轮上下文注入(环境块 + AGENTS.md)—— 修复此前「headless CLI
    // 注册而 GUI 从不注册」的半接线(exec 侧 builtin_hooks.rs 头注释声称
    // 桌面已注册,与实际不符)。实现住在 `crate::domain::prompt_env`(exec crate
    // 拖 clap/opentelemetry,不适合 GUI 依赖)。注入通道 UserPromptSubmit
    // 首轮 InjectMessage,引擎循环零触碰;hook 实例随 thread 生命周期,
    // 每会话只注一次。AGENTS.md 挂 `[active] agents_md` 开关(缺省开,
    // 与 headless.rs 同口径);环境块恒开(主流 agent 均默认注入)。
    // 字节上限读桌面偏好 `agents_md_max_bytes`(缺省 None = 不截断,
    // 完整注入;设置后超限字符边界截断并附提示)。
    if cfg_snapshot.active.agents_md.unwrap_or(true) {
        let user_data_dir = zhuye_config::data_path_or_relative(&[]);
        hook_engine.register(crate::domain::prompt_env::AgentsMdHook::new(
            agent.workspace(),
            Some(user_data_dir),
            agent.agents_md_max_bytes(),
        ));
    }
    hook_engine.register(crate::domain::prompt_env::EnvContextHook::new(
        agent.workspace(),
    ));
    let recall_sid = sid.map_or_else(String::new, |s| s.to_string());
    let mut recall_hook = crate::domain::recall_hook::CrossSessionRecallHook::new(recall_sid);
    if zhuye_memory::backend_from_env() == zhuye_memory::MemoryBackend::Sqlite {
        recall_hook = recall_hook.with_workspace_filter(agent.workspace().display().to_string());
    }
    hook_engine.register(recall_hook);

    // 持久化:仅在 sid = Some 时挂 recorder + 固定 id。bind 命令前不挂,
    // 避免随机 id 产生空文件污染 `~/.zhuye/sessions/`。
    let mut cfg = AgentConfig::new(model_spec.clone(), agent.workspace())
        .with_approvals(true)
        .with_policy(policy)
        .with_effort_model_routes(effort_model_routes)
        .with_max_iterations(zhuye_core::config::max_iterations_from_env(
            cfg_snapshot.active.max_iterations,
        ))
        .with_goal_max_turns(cfg_snapshot.goal.as_ref().and_then(|g| g.max_turns))
        .with_sandbox_default(Some(super::sandbox::effective_os_sandbox_enabled(
            cfg_snapshot.sandbox.os_level.unwrap_or(true),
        )))
        .with_approval_policy(agent.effective_pinned_approval_policy(sid))
        .with_token_budget(zhuye_core::config::token_budget_from_env(
            cfg_snapshot
                .token_budget
                .as_ref()
                .and_then(|section| section.session_total_tokens),
        ))
        // coding plan 配额追踪:config 声明了 `[[<组id>.credentials]].quota`
        // 时为 Some;model_call 节点据此在调用后记录用量,窗口耗尽 → 冷却 +
        // `QuotaExhausted` 事件 + 池内 failover(与 TUI/headless 行为对齐)。
        .with_quota_tracker(agent.inner.quota_tracker.lock().clone())
        // v1.11 桌面#5:多目录综合工作区 —— GUI 配置的附加目录拼进
        // sandbox_writable(与 `[sandbox].writable_dirs` 同源),文件类
        // 工具的沙箱边界对附加目录放行(主工作区仍是规范根)。bind 时
        // 快照,会话生命周期内不变(与 workspace 语义一致)。
        .with_sandbox_writable(merged_sandbox_writable(
            cfg_snapshot.sandbox.writable_dirs.clone(),
            agent.additional_dirs(),
        ))
        // workspace-write:`[sandbox].allow_network` 接进运行时。此前只
        // 写进 toml 不被消费,bash 恒为禁网;设置页拨动后经 reload 的
        // sandbox 段重绑生效。true = Seatbelt `(allow network*)`,false =
        // 拒出站但放行 localhost 与 Unix socket(上游 os_sandbox)。
        .with_sandbox_network(Some(cfg_snapshot.sandbox.allow_network))
        .with_sandbox_protect_git(cfg_snapshot.sandbox.protect_git)
        // 默认思考强度:`[model].reasoning_effort` → 会话初始档位(与 CLI
        // headless 同款接线,此前桌面端未接 —— GUI 会话初始恒为 low,用户
        // 配置的默认档位死信)。运行时 `Op::SetEffort` 仍可随时覆盖;每次
        // bind 重建线程都重新读配置,设置页改档后重绑即生效。
        .with_initial_effort(cfg_snapshot.resolve_reasoning_effort())
        // 上下文窗口覆盖表:`[context_windows]` / `[model].context_window`
        // → 运行时查找表(exec bootstrap 同款装配)。此前桌面未装配,
        // SessionConfigured.context_window_size 恒走内置回退表 —— 本地
        // 扩窗模型(如 1M)的配置死信,GUI 容量卡分母错误。
        .with_context_window_overrides(cfg_snapshot.effective_context_window_overrides(&model_spec))
        // 工具级环境变量（web_search 的 BRAVE_API_KEY 等）。
        .with_tool_env(tool_env.clone());
    // 治理配置在构建线程时快照，与上游运行时保持一致。
    cfg.strict_tool_journal = cfg_snapshot.tool_journal.as_ref().is_some_and(|s| s.strict);
    cfg.serial_turns = cfg_snapshot
        .turn_scheduling
        .as_ref()
        .is_some_and(|s| s.serial);
    cfg.task_budget_limits = cfg_snapshot.task_budget.as_ref().map(|s| s.limits());
    cfg.dynamic_context = cfg_snapshot
        .dynamic_context
        .as_ref()
        .is_some_and(|s| s.enabled);
    cfg.provenance_mode = cfg_snapshot
        .provenance
        .as_ref()
        .and_then(|s| s.mode.as_deref())
        .and_then(zhuye_tools::sanitize::provenance::ProvenanceMode::parse)
        .unwrap_or_default();
    cfg.tool_defer_enabled = zhuye_plugin::bundled_tool_gates(
        &cfg_snapshot.plugins.enabled_plugins,
        &cfg_snapshot.plugins.disabled_plugins,
    )
    .tool_defer;
    if let Some(section) = &cfg_snapshot.cache_warming {
        cfg.enable_cache_warming(section.resolved());
    }
    if let Some(section) = &cfg_snapshot.tool_results {
        let resolved = section.resolved();
        cfg.result_budget = Some(Arc::new(zhuye_tools::result_budget::ResultBudget {
            enabled: true,
            max_inline_bytes: resolved.max_inline_bytes,
            preview_chars: resolved.preview_chars,
            persist: resolved.persist,
        }));
    }
    // 权限层:与 CLI 同构的三层 store(config > project > user)+ YOLO 分类器。
    // 此前桌面端未挂解析器 —— CLI 里生效的 deny 规则在桌面端被静默忽略。
    cfg = super::permissions::apply_permission_layers(cfg, &cfg_snapshot, &agent.workspace());
    // 会话 telemetry sink:线程、压缩摘要器与子代理工厂共用同一份,子代理的
    // 模型调用进同一会话的 model-io 落库(与 headless 一致)。
    let telemetry_sink = build_telemetry_sink(&cfg_snapshot, sid);
    cfg = cfg.with_telemetry(telemetry_sink.clone());
    cfg.prompt_guard = prompt_guard.clone();
    cfg.guard_stats = guard_stats.clone();
    // MCP elicitation:线程审批上下文指向 agent 生命周期唯一的等待表,
    // lifecycle 转发器登记的 waiter 与 `Op::McpElicitationResponse` 回执
    // 路由同表(exec bootstrap「宿主与 AgentConfig 同一张表」的桌面等价
    // 物)。rebind 清空重建 —— 旧会话未决请求随 oneshot drop 快速失败。
    let elicitations = agent.inner.mcp_elicitations.lock().clone();
    elicitations.lock().clear();
    cfg.approval_context.mcp_elicitations = elicitations;
    let mut mounted_m4: Option<(ThreadId, zhuye_core::config::M4Deps)> = None;
    let mut mounted_subagents = None;
    if let Some(sid) = sid {
        // 活跃 agent 名:桌面端偏好(缺省 "default",与 CLI 一致)——
        // 决定加载哪条 agent 定义,以及记忆目录(`.zhuye/agent-memory/<agent>/`)，
        // 与 GUI 的 Agents 视图 / Memory 视图同源。
        let active_agent = agent.active_agent();
        // `bootstrap_m4` 不可失败(提示词扫描等失败在上游内部降级为日志),
        // 直接接 recorder —— 持久化是承诺而非 nice-to-have,GuardedRecorder
        // 的接线不依赖可失败的组装步骤。compact 主前缀槽同时交给线程:
        // model_call 节点往槽里写主请求前缀,摘要器读它复用 prompt cache。
        let (m4_out, compact_prefix_slot) = bootstrap_session_m4(
            &agent.workspace(),
            &active_agent,
            &cfg.current_model(),
            &registry,
            sid,
            &cfg_snapshot,
            telemetry_sink.clone(),
        );
        // exec 专属的记忆 / 偏好工具随会话装配注册(headless 同款接线):
        // 模型经 `memory` 固化发现、经 `preference` 观察用户偏好。
        super::exec_tools::register_memory_tools(&agent.inner.tools, &m4_out, &active_agent, sid);
        let zhuye_session::M4BootstrapOutput { deps: mut m4, .. } = m4_out;
        // Skill 目录与按需加载工具必须来自同一份 catalog。CLI bootstrap
        // 已注册这两项；桌面此前只展示目录，模型却拿不到 load_skill。
        agent
            .inner
            .tools
            .register_runtime_tool(Arc::new(zhuye_skills::LoadSkillTool::new(
                m4.skills.clone(),
            )));
        agent.inner.tools.register_runtime_tool(Arc::new(
            zhuye_skills::ReadSkillResourceTool::new(m4.skills.clone()),
        ));
        m4.recorder = Some(Arc::new(
            super::session_coordinator::recorder_guard::GuardedRecorder::new(
                zhuye_rollout::JsonlRolloutWriter::new(zhuye_rollout::path::default_base(), sid),
                agent.sessions().gate_for(sid),
            ),
        ));
        super::subagents::expose_task_tools(&m4, agent.task_manager());
        cfg = cfg
            .with_m4(m4.clone())
            .with_session_id(sid)
            .with_compact_main_prefix_slot(compact_prefix_slot);
        // 会话笔记工具 + 子代理 `call_<role>` 工具 —— 此前桌面端**都没注册**:
        // agent 既写不了会话笔记(GUI 的笔记面板因此永远是空的),也委派不了
        // 子任务(Inspector 的子代理区块因此永远是空的)。口径与 CLI 的
        // `bootstrap_m5` 同款(见 `state/subagents.rs`)。
        super::subagents::register_note_tool(&agent.inner.tools, &m4);
        let subagent_factory = super::subagents::bootstrap_subagents(
            &agent.workspace(),
            &cfg.current_model(),
            &registry,
            sid,
            m4.recorder.clone(),
            &m4,
            &agent.inner.tools,
            &cfg_snapshot,
        );
        // 子代理的模型调用经会话 sink 落 model-io(headless 同款接线;不设则
        // 子代理调用不落库,Traces 视图缺子会话)。
        subagent_factory.set_telemetry(telemetry_sink.clone());
        let subagent_runtime = Arc::new(zhuye_core::SubagentRuntimeRegistry::new());
        subagent_factory.set_runtime_registry(subagent_runtime.clone());
        cfg = cfg.with_subagent_runtime(subagent_runtime);
        apply_coordinator_mode(
            agent,
            &agent.workspace(),
            &subagent_factory,
            &m4,
            &cfg_snapshot,
        );
        mounted_subagents = Some(subagent_factory);
        mounted_m4 = Some((sid, m4));
    }
    if !preload.is_empty() {
        cfg = cfg.with_preload_messages(preload);
    }
    if let Some(mode) = initial_mode {
        cfg = cfg.with_initial_permission_mode(mode);
    }

    // v1.x side-channel driver:引擎原生旁路 agent(WP9,develop 收编)。
    // 工厂与 facade `build_side_channel_driver` 同口径:按 agent 定义名
    // `build_default_m4` 构独立 AgentThread,recorder = None(不写主
    // 历史),取消令牌由 registry 生成 —— 主 agent 的 interrupt 不会误杀。
    //
    // **registry 是进程级的**(`MinimalAgentInner.side_channels`,Arc 共享
    // 状态):desktop 每次 rebind 重建 thread/driver,但 registry 状态
    // (在跑的通道 / 事件流)跨 rebind 存活 —— 查询与取消始终可达。
    // 工厂闭包动态读 workspace / model_spec:rebind 换工作区或热重载换
    // 模型后,新 side-channel 立即用当前值。
    let side_driver = {
        let inner_for_side = Arc::clone(&agent.inner);
        // 与上方 L81 同一份进程级 registry(初始化只此一次,无需再走
        // lock + expect 重取)。
        let registry_for_side = Arc::clone(&registry);
        let tools_for_side = Arc::clone(&agent.inner.tools);
        // workspace-write:侧通道线程与主线程同源的可写目录与网络开关。
        // 此前侧通道 AgentConfig 不带这两项 —— 空可写根 + 禁网,与主
        // 线程不一致(bind 时快照,与主线程同生命周期)。
        let sandbox_writable_for_side = merged_sandbox_writable(
            cfg_snapshot.sandbox.writable_dirs.clone(),
            agent.additional_dirs(),
        );
        let sandbox_network_for_side = cfg_snapshot.sandbox.allow_network;
        let sandbox_protect_git_for_side = cfg_snapshot.sandbox.protect_git;
        // 侧通道 M4 与主线程读同一份配置快照(rebind 时随工厂一起重建)。
        let cfg_for_side = cfg_snapshot.clone();
        // v1.x 修复:主会话的模式句柄 —— 侧通道线程此前以默认 Auto + 零
        // hook 运行,主会话处于 Plan 模式时侧通道可写全量工具(边界穿透)。
        // 与 CLI 侧通道工厂(builder.rs build_side_channel_factory)对齐:
        // 模式经 inherited_approval_mode 共享翻转,InheritedPlanGate 直接读
        // 父级模式判定只读边界(不依赖侧线程自身模式)。
        let parent_mode = cfg.permission_mode.clone();
        // 侧通道线程与主线程同源的工具级 env（web_search key 等）与提示注入守卫。
        let tool_env_for_side = tool_env.clone();
        let side_prompt_guard = prompt_guard.clone();
        let side_guard_stats = guard_stats.clone();
        let factory: zhuye_core::side_channel::SideThreadFactory = Arc::new(
            move |agent_name: &str, cancel: tokio_util::sync::CancellationToken| {
                let workspace = inner_for_side.host_workspace.workspace();
                let model = inner_for_side.model_spec.read().clone();
                // 不写主历史:侧通道 M4 不挂 rollout writer。
                let m4 = bootstrap_side_channel_m4(
                    &workspace,
                    agent_name,
                    &model,
                    &registry_for_side,
                    &cfg_for_side,
                );
                let mut side_cfg = AgentConfig::new(model, workspace)
                    .with_m4(m4)
                    .with_cancel(cancel)
                    .with_sandbox_writable(sandbox_writable_for_side.clone())
                    .with_sandbox_network(Some(sandbox_network_for_side))
                    .with_sandbox_protect_git(sandbox_protect_git_for_side)
                    .with_tool_env(tool_env_for_side.clone());
                side_cfg.inherited_approval_mode = Some(parent_mode.clone());
                side_cfg.prompt_guard = side_prompt_guard.clone();
                side_cfg.guard_stats = side_guard_stats.clone();
                let side_thread = AgentThread::new(
                    side_cfg,
                    Arc::clone(&registry_for_side),
                    Arc::clone(&tools_for_side),
                    None,
                    None,
                );
                side_thread.register_hook(zhuye_core::side_channel::InheritedPlanGate::new(
                    parent_mode.clone(),
                ));
                Ok(side_thread)
            },
        );
        zhuye_core::side_channel::SideChannelDriver::new(agent.inner.side_channels.clone(), factory)
    };
    cfg = cfg.with_side_channel_driver(side_driver);

    // 插件挂载材料快照:model spec 与线程配置一致；启用列表在异步
    // 挂载时读取最新配置，避免排队期间的设置变更被旧快照覆盖。
    let model_for_plugins = cfg.current_model();
    let plugin_bridge = mounted_m4.as_ref().map(|(sid, _)| {
        let (bridge, ready) = super::plugin_hooks::PluginHookBridge::new(*sid, cfg.cancel.clone());
        hook_engine.register(super::plugin_hooks::PluginHookForwarder(bridge.clone()));
        (bridge, ready)
    });
    let registry_for_mount = Arc::clone(&registry);

    if let Some(factory) = mounted_subagents {
        factory.set_parent_config(cfg.clone());
    }
    let thread = Arc::new(AgentThread::new(
        cfg,
        registry,
        agent.inner.tools.clone(),
        Some(sanitizer),
        Some(hook_engine),
    ));
    // goal-queue 插件启用时给模型补 `queue` / `goal` 工具入口(headless 同款)。
    if let Some(sid) = sid {
        super::exec_tools::wire_goal_queue(agent, &thread, sid, &cfg_snapshot);
    }

    let plugin_mount = mounted_m4
        .zip(plugin_bridge)
        .map(|((sid, m4), (bridge, ready))| {
            let (activate, activation) = tokio::sync::watch::channel(false);
            *agent.inner.plugin_hook_slot.lock() = Some(super::plugin_hooks::PluginHookSlot {
                thread: Arc::downgrade(&thread),
                bridge: bridge.clone(),
                activate,
            });
            super::plugins::PluginMount {
                sid,
                thread: thread.clone(),
                hook_engine: bridge.engine.clone(),
                bridge,
                ready,
                activation,
                m4,
                model: model_for_plugins,
                registry: registry_for_mount,
                child_registry: cfg_snapshot.to_child_registry().map(Arc::new),
                quota_tracker: agent.inner.quota_tracker.lock().clone(),
            }
        });

    // 插件运行时仅在真实会话挂载。重绑完成后异步启动挂载；线程的
    // SessionStart 和用户输入等待挂载，避免首条事件遗漏插件能力。
    if let Some(mount) = plugin_mount {
        super::plugins::spawn_mount(agent, mount);
    }

    Ok(thread)
}
