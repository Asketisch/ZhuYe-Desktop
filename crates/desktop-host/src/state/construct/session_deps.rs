//! 会话级依赖装配 —— 上游 `zhuye-session` 装配单源的桌面落点。
//!
//! `ZhuyeConfig → M4Deps / coordinator` 的映射住在上游 `zhuye_session`
//! (headless 与库门面共用的单一事实源);本模块只负责把桌面特有的输入
//! 接进去:**线程构造时的内存配置快照**(与 `construct_thread` 其余装配
//! 同源,不再每次重读磁盘)、会话绑定的 telemetry sink、compact 主前缀槽
//! 与 coordinator 模式的团队 spec 同步。

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use parking_lot::RwLock;
use tokio_util::sync::CancellationToken;
use zhuye_core::config::{CompactPrefixSlot, M4Deps};
use zhuye_core::side_channel::{InheritedPlanGate, SideChannelDriver, SideThreadFactory};
use zhuye_core::{AgentConfig, AgentThread};
use zhuye_llm::SharedModelRegistry;
use zhuye_protocol::ThreadId;
use zhuye_subagent::SubAgentFactory;
use zhuye_telemetry::TelemetrySink;
use zhuye_tools::ToolRegistry;

use crate::state::MinimalAgent;

/// 按配置构造当前会话的本地 telemetry sink。
///
/// 与上游 `ZhuyeBuilder` 的默认语义一致：未配置时默认开启；显式
/// `enabled = false` 才关闭。model-io 文件名绑定会话 ID，便于 Traces 视图
/// 与会话列表关联。
pub fn build_telemetry_sink(
    cfg: &zhuye_config::ZhuyeConfig,
    sid: Option<ThreadId>,
) -> Option<Arc<TelemetrySink>> {
    let default_section = zhuye_config::TelemetrySection::default();
    let section = cfg.telemetry.as_ref().unwrap_or(&default_section);
    if !section.is_enabled() {
        return None;
    }
    let base_dir = section
        .dir
        .clone()
        .unwrap_or_else(|| zhuye_telemetry::resolve_traces_dir(None));
    let session_id = sid.unwrap_or_default().to_string();
    let write_cfg = zhuye_telemetry::TelemetryWriteConfig {
        redact: section.should_redact(),
        max_bytes: section
            .max_bytes
            .map_or(zhuye_telemetry::model::MAX_FIELD_CHARS, |n| n as usize),
    };
    let sink = zhuye_telemetry::TelemetrySink::new_with_config(
        base_dir,
        session_id,
        write_cfg,
        section.should_record_tool_schemas(),
    );
    if let Some(langfuse) = cfg.hooks.langfuse_tracker.as_ref()
        && langfuse.enabled.unwrap_or(false)
        && let (Some(endpoint), Some(public_key), Some(secret_key)) = (
            langfuse.endpoint.as_ref(),
            langfuse.public_key.as_ref(),
            langfuse.secret_key.as_ref(),
        )
        && !endpoint.is_empty()
        && !public_key.is_empty()
        && !secret_key.is_empty()
    {
        let exporter =
            zhuye_telemetry::LangfuseExporter::start(Some(zhuye_telemetry::LangfuseConfig {
                endpoint: endpoint.clone(),
                public_key: public_key.clone(),
                secret_key: secret_key.clone(),
                batch_size: 64,
            }));
        sink.set_langfuse(exporter);
    }
    Some(sink)
}

/// 为真实会话引导 `M4Deps`,并返回与压缩摘要器共享的 compact 主前缀槽。
///
/// 相对库门面 `build_default_m4` 传入的桌面特有输入:
/// - 配置取线程构造时的内存快照(门面每次重读磁盘默认配置);
/// - `telemetry`:摘要器经会话 sink 落 model-io;
/// - `compact_prefix_slot`:引擎每次主请求后把 `(system, tools)` 写进槽,
///   摘要器复用它发请求以命中主对话的 prompt cache —— 不接则摘要请求
///   恒走无缓存前缀(与 headless / 门面不一致,压缩更贵更慢);
/// - rollout 由调用方挂 `GuardedRecorder`(会话写入协调),这里不建 writer。
///
/// 返回完整的 `M4BootstrapOutput`:`deps` 之外,`memory_stack` 与
/// `preferences_path` 供 exec 专属的 `memory` / `preference` 工具挂载。
pub fn bootstrap_session_m4(
    workspace: &Path,
    active_agent: &str,
    model: &str,
    registry: &SharedModelRegistry,
    sid: ThreadId,
    cfg: &zhuye_config::ZhuyeConfig,
    telemetry: Option<Arc<TelemetrySink>>,
) -> (zhuye_session::M4BootstrapOutput, CompactPrefixSlot) {
    let compact_prefix_slot: CompactPrefixSlot = Arc::new(RwLock::new(None));
    let out = zhuye_session::bootstrap_m4(zhuye_session::M4BootstrapOptions {
        workspace,
        agent_name: active_agent,
        model,
        registry,
        thread_id: sid,
        cfg,
        extra_prompt_dirs: &[],
        extra_skill_dirs: &[],
        rollout_base: None,
        rollout_enabled: false,
        toml_trigger_tokens: cfg.compact.trigger_tokens,
        telemetry,
        compact_prefix_slot: Some(compact_prefix_slot.clone()),
        tools: None,
        // 上游 facade/exec 同口径:桌面会话暂未接会话级 skill 隔离开关,保持既有加载行为。
        isolate_skills: false,
    });
    (out, compact_prefix_slot)
}

/// 侧通道线程的 `M4Deps`:不挂 rollout,也不共享主会话的前缀槽与 telemetry。
pub fn bootstrap_side_channel_m4(
    workspace: &Path,
    agent_name: &str,
    model: &str,
    registry: &SharedModelRegistry,
    cfg: &zhuye_config::ZhuyeConfig,
    telemetry: Option<Arc<TelemetrySink>>,
    tools: Option<&zhuye_tools::ToolRegistry>,
) -> M4Deps {
    zhuye_session::bootstrap_m4(zhuye_session::M4BootstrapOptions {
        workspace,
        agent_name,
        model,
        registry,
        thread_id: ThreadId::new(),
        cfg,
        extra_prompt_dirs: &[],
        extra_skill_dirs: &[],
        rollout_base: None,
        rollout_enabled: false,
        toml_trigger_tokens: cfg.compact.trigger_tokens,
        telemetry,
        // 上游 side_channel 同口径:独立空槽 —— 侧线程摘要器命中自身前缀
        // 缓存,不与主对话共享(None 则摘要请求恒走无缓存前缀)。
        compact_prefix_slot: Some(Arc::new(RwLock::new(None))),
        tools,
        // 同上游 facade/exec 口径:保持既有 skill 加载行为,暂未接隔离开关。
        isolate_skills: false,
    })
    .deps
}

/// 构造 v1.x side-channel driver —— 引擎原生旁路 agent(WP9,develop 收编)。
///
/// 安全与观测继承与上游 `zhuye_session::build_side_channel_factory` 同口径
/// (此前桌面闭包缺这些项,侧通道绕过 deny 规则且无脱敏):
/// - `approvals` / `permission_resolver` / `yolo_classifier` / `yolo_threshold`
///   自父线程配置继承 —— 审批门与配置的 deny 规则对侧通道同样生效;
/// - routing policy / telemetry / sanitizer(`[sanitize]` 段)/ compact 主前缀槽
///   随父配置接入。
///
/// 桌面超集保持:sandbox writable/network/protect_git(含 GUI 附加目录)、
/// prompt_guard / guard_stats、InheritedPlanGate。不变量:recorder = None
/// (事件不进主会话 rollout 历史);工具注册表逐 spawn 独立复制,侧通道的
/// 工具注册 / 改写不回灌主线程。workspace / model 由闭包动态读 inner ——
/// rebind 换工作区或热重载换模型后,新 side-channel 立即用当前值。
///
/// **registry 是进程级的**(`MinimalAgentInner.side_channels`,Arc 共享
/// 状态):desktop 每次 rebind 重建 thread/driver,但 registry 状态(在跑的
/// 通道 / 事件流)跨 rebind 存活 —— 查询与取消始终可达。
pub fn build_side_channel_driver(
    agent: &MinimalAgent,
    cfg: &AgentConfig,
    cfg_snapshot: &zhuye_config::ZhuyeConfig,
    registry: SharedModelRegistry,
    telemetry_sink: Option<Arc<TelemetrySink>>,
    prompt_guard_pair: crate::state::prompt_guard::PromptGuardPair,
    tool_env: HashMap<String, String>,
) -> SideChannelDriver {
    let inner_for_side = Arc::clone(&agent.inner);
    // 进程级 side-channel registry 提前取出(闭包 move 走 inner_for_side)。
    let side_channels = agent.inner.side_channels.clone();
    let registry_for_side = registry;
    let tools_for_side = Arc::clone(&agent.inner.tools);
    // workspace-write:侧通道线程与主线程同源的可写目录(GUI 附加目录并入)
    // 与网络开关,bind 时快照,与主线程同生命周期。
    let sandbox_writable_for_side = crate::state::sandbox_writable::merged_sandbox_writable(
        cfg_snapshot.sandbox.writable_dirs.clone(),
        agent.additional_dirs(),
    );
    let sandbox_network_for_side = cfg_snapshot.sandbox.allow_network;
    let sandbox_protect_git_for_side = cfg_snapshot.sandbox.protect_git;
    // 侧通道 M4 与主线程读同一份配置快照(rebind 时随工厂一起重建)。
    let cfg_for_side = cfg_snapshot.clone();
    // 主会话的模式句柄:侧通道线程以 inherited_approval_mode 共享翻转,
    // InheritedPlanGate 直接读父级模式判定只读边界(不依赖侧线程自身模式)。
    let parent_mode = cfg.permission_mode.clone();
    // 上游 side_channel 单源的安全继承项:审批门 / 权限解析器 / YOLO 分类与
    // 阈值 / 路由策略 / 脱敏段 / telemetry。
    let parent_approvals = cfg.approvals;
    let parent_resolver = cfg.permission_resolver.clone();
    let parent_yolo_classifier = cfg.yolo_classifier.clone();
    let parent_yolo_threshold = cfg.yolo_threshold;
    let (side_prompt_guard, side_guard_stats) = prompt_guard_pair;
    let sanitizer_cfg = cfg_snapshot.sanitize.clone();
    // 侧通道线程与主线程同源的工具级 env(web_search key 等)。
    let tool_env_for_side = tool_env;
    let side_telemetry = telemetry_sink;
    let factory: SideThreadFactory =
        Arc::new(move |agent_name: &str, cancel: CancellationToken| {
            let workspace = inner_for_side.host_workspace.workspace();
            let model = inner_for_side.model_spec.read().clone();
            // 独立复制主会话工具注册表:侧通道的工具注册 / 改写不回灌主线程
            // (上游 side_channel 不变量「防止侧通道污染主工具集」)。
            let side_tools = Arc::new(ToolRegistry::new());
            for (name, source) in tools_for_side.list_with_source() {
                if let Some(tool) = tools_for_side.get(&name) {
                    side_tools.register_with_source(source, tool);
                }
            }
            // 不写主历史:侧通道 M4 不挂 rollout writer。
            let m4 = bootstrap_side_channel_m4(
                &workspace,
                agent_name,
                &model,
                &registry_for_side,
                &cfg_for_side,
                side_telemetry.clone(),
                Some(&side_tools),
            );
            let mut side_cfg = zhuye_session::apply_zhuye_config(
                AgentConfig::new(model.clone(), workspace),
                &cfg_for_side,
                zhuye_session::AgentConfigOptions {
                    approvals: Some(parent_approvals),
                    cancel: Some(cancel),
                    policy: Some(Arc::new(cfg_for_side.routing_policy_with(&model))),
                    m4: Some(m4),
                    telemetry: side_telemetry.clone(),
                    extra_tool_env: tool_env_for_side.clone(),
                    prompt_guard: side_prompt_guard.clone(),
                    guard_stats: side_guard_stats.clone(),
                    apply_permissions: false,
                    ..Default::default()
                },
            )
            // 保留桌面附加目录并入后的可写目录及未缺省配置覆盖。
            .with_sandbox_writable(sandbox_writable_for_side.clone())
            .with_sandbox_network(Some(sandbox_network_for_side))
            .with_sandbox_protect_git(sandbox_protect_git_for_side);
            side_cfg.inherited_approval_mode = Some(parent_mode.clone());
            side_cfg.yolo_classifier = parent_yolo_classifier.clone();
            side_cfg.yolo_threshold = parent_yolo_threshold;
            if let Some(resolver) = &parent_resolver {
                side_cfg = side_cfg.with_permission_resolver(resolver.clone());
            }
            let side_thread = AgentThread::new(
                side_cfg,
                Arc::clone(&registry_for_side),
                Arc::clone(&side_tools),
                Some(zhuye_session::build_sanitizer(sanitizer_cfg.as_ref())),
                None,
            );
            side_thread.register_hook(InheritedPlanGate::new(parent_mode.clone()));
            Ok(side_thread)
        });
    SideChannelDriver::new(side_channels, factory)
}

/// 按 `[coordinator]` 配置装配 coordinator 模式(与上游 headless 同款)。
///
/// 开启时 system prompt 的 `Coordinator` 段已随 `bootstrap_m4` 注入;这里
/// 补齐运行期的另一半 —— worker 的 worktree 隔离(Git 根探测失败即登记
/// 隔离错误、拒绝派发而不是回退共享目录)、`[Coordinator Principle]` footer
/// 与 scratchpad 的 `WriteNote` / `ReadNotes` 工具;关闭时整体撤除。
///
/// 团队成员 spec 经 `TaskManager::sync_team_specs` 从异步 team store 读出,
/// 在宿主运行时上补入 —— 它只被角色查找读取,至少隔一轮模型调用,无需
/// 阻塞线程构造。
pub fn apply_coordinator_mode(
    agent: &MinimalAgent,
    workspace: &Path,
    factory: &Arc<SubAgentFactory>,
    m4: &M4Deps,
    cfg: &zhuye_config::ZhuyeConfig,
) {
    let tools = agent.tools();
    zhuye_session::apply_coordinator_from_config(cfg, workspace, Some(m4), factory, &tools);

    let default_section = zhuye_config::CoordinatorSection::default();
    let section = cfg.coordinator.as_ref().unwrap_or(&default_section);
    if !zhuye_task::coordinator::CoordinatorConfig::from_env_or_config(section).enabled {
        return;
    }
    let task_manager = agent.task_manager();
    let factory = Arc::clone(factory);
    agent.spawn_task(async move {
        if let Err(error) = task_manager.sync_team_specs(&factory).await {
            tracing::warn!(%error, "coordinator: sync_team_specs 失败");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// coordinator 开关决定 worker 隔离与 scratchpad 工具是否装配:关闭时
    /// 不留痕迹;开启后模式生效,`WriteNote` / `ReadNotes` 进共享工具表。
    /// 此前桌面从不装配这一半 —— system prompt 已声明 coordinator,worker
    /// 却在共享目录裸跑、笔记工具不存在。
    #[tokio::test]
    async fn coordinator_mode_follows_config_switch() {
        let agent = MinimalAgent::new_empty_isolated();
        let workspace = tempfile::tempdir().unwrap();
        // 工作区显式传入:scratchpad 落在临时目录,不写进仓库。
        let registry: SharedModelRegistry = Arc::new(zhuye_llm::ModelRegistry::new());
        let factory = Arc::new(SubAgentFactory::new(
            ThreadId::new(),
            "stub/test",
            registry.clone(),
            None,
            agent.tools(),
            tokio_util::sync::CancellationToken::new(),
            None,
        ));
        let deps = |toml: &str| {
            let cfg = zhuye_config::load_from_str(toml).expect("config parses");
            let sid = ThreadId::new();
            let (out, _) = bootstrap_session_m4(
                workspace.path(),
                "default",
                "stub/test",
                &registry,
                sid,
                &cfg,
                None,
            );
            (out.deps, cfg)
        };

        let (m4, off) = deps("[coordinator]\nenabled = false\n");
        apply_coordinator_mode(&agent, workspace.path(), &factory, &m4, &off);
        assert!(
            !factory.is_coordinator_mode(),
            "关闭时不得进入 coordinator 模式"
        );
        assert!(agent.tools().get("WriteNote").is_none());

        let (m4, on) = deps("[coordinator]\nenabled = true\n");
        apply_coordinator_mode(&agent, workspace.path(), &factory, &m4, &on);
        // 团队 spec 同步经宿主运行时补入,让出一轮保证任务跑完再断言。
        tokio::task::yield_now().await;
        assert!(
            factory.is_coordinator_mode(),
            "开启后必须进入 coordinator 模式"
        );
        assert!(factory.coordinator_footer().is_some());
        assert!(
            agent.tools().get("WriteNote").is_some(),
            "scratchpad 写工具必须注册"
        );
        assert!(
            agent.tools().get("ReadNotes").is_some(),
            "scratchpad 读工具必须注册"
        );
    }

    /// 会话笔记工具按 runtime 来源注册(与 exec bootstrap 经
    /// `zhuye_session::bootstrap_m4` 注册同款):自报的 `Auto` 被 floor 抬到
    /// `Prompt`,工具定义进 prompt_guard 扫描面。
    #[test]
    fn note_tool_is_registered_with_runtime_floor() {
        let _agent = MinimalAgent::new_empty_isolated();
        let workspace = tempfile::tempdir().unwrap();
        let cfg = zhuye_config::ZhuyeConfig::default();
        let registry: SharedModelRegistry = Arc::new(zhuye_llm::ModelRegistry::new());
        let (out, _) = bootstrap_session_m4(
            workspace.path(),
            "default",
            "stub/test",
            &registry,
            ThreadId::new(),
            &cfg,
            None,
        );
        let tools = Arc::new(zhuye_tools::ToolRegistry::new());
        crate::state::subagents::register_note_tool(&tools, &out.deps);
        let tool = tools.get("add_session_note").expect("笔记工具已注册");
        assert_eq!(
            tool.required_permission(),
            zhuye_protocol::PermissionMode::Prompt
        );
        assert_eq!(
            tools.list_with_source(),
            vec![(
                "add_session_note".to_string(),
                zhuye_tools::ToolSource::Runtime
            )]
        );
    }
}
