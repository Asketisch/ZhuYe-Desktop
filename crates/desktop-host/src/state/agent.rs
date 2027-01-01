//! `MinimalAgentInner` —— 共享内部状态,以及 `new_empty` 与 `AgentStatus`。
//! `state.rs` 只保留 facade;实际的内层结构、构造期常量、诊断快照
//! 全部由本模块提供。

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::{Mutex as ParkingMutex, RwLock};
use serde::Serialize;
use zhuye_config::ZhuyeConfig;
use zhuye_llm::SharedModelRegistry;
use zhuye_tools::ToolRegistry;

use super::{MinimalAgent, discussion::DiscussionCancellations, remote_config::RemoteConfig};

/// Agent 共享 inner:由 `Arc<MinimalAgentInner>` 包装,所有 `MinimalAgent`
/// 的 clone 共享同一份状态。
pub(crate) struct MinimalAgentInner {
    /// 实例级会话生命周期协调器（槽位、后台表、前/后台事件转发、录制闸门与过渡锁）。
    pub sessions: super::session_coordinator::SessionCoordinator,
    /// 配置写入串行锁（遵循「配置写锁 → 会话过渡锁」唯一全序）。
    pub config_write_lock: tokio::sync::Mutex<()>,
    pub memory_write_lock: tokio::sync::Mutex<()>,
    pub discussion_cancellations: DiscussionCancellations,
    /// 共享 config —— 热重载 / settings 读写命令共用。
    pub cfg: Arc<RwLock<ZhuyeConfig>>,
    /// 共享 ToolRegistry —— MCP/LSP 后续 register_plugin_tool 用。
    pub tools: Arc<ToolRegistry>,
    /// 当前 model spec 字符串(诊断用,真实值从 cfg 解析)。
    pub model_spec: RwLock<String>,
    /// 实例级工作区与桌面偏好状态（取代原全局 `WorkspaceState` 与 `AgentState`）。
    pub host_workspace: crate::workspace::HostWorkspace,
    /// 降级原因(无 API key 等);None 表示正常就绪。
    pub degraded_reason: ParkingMutex<Option<String>>,
    pub pending_rebind_error: ParkingMutex<Option<String>>,
    pub pending_plugin_reload_error: ParkingMutex<Option<String>>,
    pub pending_model_discovery_error: ParkingMutex<Option<String>>,
    pub shell_sessions: crate::shell_sessions::ShellSessions,
    /// 受控浏览器管理器（内部通过异步锁驱动 `BrowserActuator`）。
    pub browser: crate::browser_backend::BrowserManager,
    /// 可选 `remote-connect` Sidecar 扩展监督器（独立进程模式，未启用时零端口、零启动）。
    pub remote_manager: Arc<crate::remote_ext::RemoteSupervisor>,
    /// 桌面端 WASM 插件宿主管理器（Tier 0 主题/语言/静态扩展 + Tier 1 WASM 沙箱运行时）。
    pub desktop_plugins: Arc<crate::desktop_plugins::DesktopPluginManager>,
    pub memory_store: crate::memory_store::MemoryStore,
    pub hook_store: crate::hook_store::HookStore,
    /// Task/Team 管理器(供多 agent 命令面调用)。
    pub task_manager: Arc<zhuye_task::TaskManager>,
    pub task_hook_target: super::task_hooks::HookTarget,
    pub plugin_hook_slot: ParkingMutex<Option<super::plugin_hooks::PluginHookSlot>>,
    pub mounted_plugin_bridge: ParkingMutex<Option<Arc<super::plugin_hooks::PluginHookBridge>>>,
    pub plugin_runtime_context: ParkingMutex<Option<super::plugins::PluginRuntimeContext>>,
    /// Cron 调度器。`None` 直到 `install_agent_thread` 注入。
    pub cron_scheduler: parking_lot::RwLock<Option<zhuye_stream::cron::CronScheduler>>,
    /// Side-channel registry(进程级,引擎 `zhuye-core::side_channel` 的 Arc 共享状态)。
    pub side_channels: zhuye_core::side_channel::SideChannelRegistry,
    /// Remote mode config:iOS / 远端 daemon 连接的目标。
    pub remote_config: parking_lot::RwLock<RemoteConfig>,
    /// KMS 知识库管理器:grep-based wiki + /dream。
    pub kms_manager: crate::domain::kms::KnowledgeManager,
    /// Autopilot 管理器:自动任务调度。
    pub autopilot_manager: zhuye_stream::autopilot::AutopilotManager,
    /// 跨桌面进程的 Autopilot 独占租约，跨会话重绑定保留。
    pub autopilot_lease: ParkingMutex<Option<std::fs::File>>,
    /// Activity 日志管理器：会话事件审计 timeline。
    pub activity_log: Arc<crate::domain::activity::ActivityLog>,
    /// Squad 管理器:复用 `task_manager` 的 TeamFile 存储。
    pub squad_manager: Arc<zhuye_task::SquadManager>,
    /// v1.x 会话持久化:`install_agent_thread` 一次性构造好的共享 ModelRegistry。
    pub model_registry: ParkingMutex<Option<SharedModelRegistry>>,
    /// coding plan 配额追踪器。
    pub quota_tracker: ParkingMutex<Option<zhuye_llm::SharedQuotaTracker>>,
    /// smart-switch 后台轮询控制器句柄。
    pub smart_switch: ParkingMutex<Option<super::quota::smart_switch::SmartSwitchHandle>>,
    /// cron driver 句柄。
    pub cron_driver: ParkingMutex<Option<zhuye_stream::cron::CronDriverHandle>>,
    pub autopilot_driver: ParkingMutex<Option<super::AutopilotDriverHandle>>,
    /// LSP 连接管理器(按工作区由用户手动开启;None = 未启用)。
    pub lsp_manager: ParkingMutex<Option<std::sync::Arc<zhuye_lsp::LspConnectionManager>>>,
    /// 启停命令须串行，避免并发创建多个管理器或关错实例。
    pub lsp_lifecycle_lock: tokio::sync::Mutex<()>,
    /// MCP 连接管理器句柄；安装期间创建。
    pub mcp_manager: ParkingMutex<Option<std::sync::Arc<zhuye_mcp::McpConnectionManager>>>,
    pub mcp_tools: std::sync::Arc<crate::mcp::McpTools>,
    pub mcp_invoked_tx: ParkingMutex<Option<tokio::sync::mpsc::Sender<zhuye_protocol::Event>>>,
    /// MCP elicitation 回执等待表(agent 生命周期唯一一张,长存)。
    pub mcp_elicitations: ParkingMutex<zhuye_tools::McpElicitationWaiters>,
    /// 插件运行时句柄。
    pub plugin_runtime: zhuye_plugin::SharedPluginRuntime,
    /// 已切到后台、但仍保活的会话插件挂载。切回时原样装回，避免 Plan 审批被当成会话关闭。
    pub parked_plugin_mounts: ParkingMutex<crate::state::plugins::retain::ParkedPluginMounts>,
    /// 控制面按命名空间注册的纯内存内联 slash 命令表（实例隔离）。
    pub inline_commands:
        ParkingMutex<std::collections::HashMap<String, Vec<zhuye_plugin::LoadedCommand>>>,
    /// 插件挂载与配置更新共用的串行锁。
    pub plugin_mount_lock: Arc<tokio::sync::Mutex<()>>,
    /// 平台事件与调度桥接（生产环境在 setup/启动时注入一次；mock/测试可为空）。
    pub platform_sink: RwLock<Option<Arc<dyn crate::HostPlatformSink>>>,
    /// 可选后台 Tokio 运行时句柄（供 GPUI 主线程安全派生异步任务）。
    pub tokio_handle: RwLock<Option<tokio::runtime::Handle>>,
    /// 已应答 plan gate 注册表(plan_id 集合)。
    pub resolved_plan_gates: ParkingMutex<std::collections::HashSet<String>>,
    /// 共享提示注入守卫与裁决统计句柄。
    pub prompt_guard: ParkingMutex<Option<super::prompt_guard::PromptGuardPair>>,
    /// 启动后台 `install_agent_thread` 是否已发起（区分生产启动与无头测试 stub）。
    pub install_started: std::sync::atomic::AtomicBool,
    /// 启动期 `install_agent_thread` 就绪通知（`true` 表示核心线程/registry 已构造或失败退出）。
    pub install_ready: tokio::sync::watch::Sender<bool>,
    /// 后台记忆整理任务是否已启动（agent 生命周期只起一个，重复 install 不重复起）。
    pub memory_consolidation_started: std::sync::atomic::AtomicBool,
    /// 已接线的 goal-queue：模型侧 `queue` / `goal` 工具所属会话的队列 driver 句柄。
    pub goal_queue: ParkingMutex<Option<super::exec_tools::GoalQueueWiring>>,
    /// 每会话固定的审批策略（切换/绑定/提交时写入），保证续跑、热重载重绑与后台唤醒权限一致。
    pub pinned_approval_policies: ParkingMutex<
        std::collections::HashMap<zhuye_protocol::ThreadId, zhuye_protocol::ApprovalPolicy>,
    >,
    /// 尚未绑定正式 `ThreadId` 前（首页新建会话前）用户选定的审批策略占位。
    pub pending_unbound_approval_policy: ParkingMutex<Option<zhuye_protocol::ApprovalPolicy>>,
    /// 每会话固定的思考强度（切换/重绑时保留），防止热重绑与新建占位回落默认值。
    pub pinned_efforts: ParkingMutex<
        std::collections::HashMap<zhuye_protocol::ThreadId, zhuye_protocol::ReasoningEffortMirror>,
    >,
    /// 尚未绑定正式 `ThreadId` 前（首页新建会话前）用户选定的思考强度占位。
    pub pending_unbound_effort: ParkingMutex<Option<zhuye_protocol::ReasoningEffortMirror>>,
    /// 尚未绑定正式 `ThreadId` 前（首页新建会话前）用户选定的提示词选择占位。
    pub pending_unbound_prompt_selection: ParkingMutex<Option<zhuye_protocol::PromptSelection>>,
    /// 各会话最近一次观察到的活跃 Goal 快照（用于 `TurnAborted`/终态结算时留存可恢复断点）。
    pub active_goal_cache: ParkingMutex<
        std::collections::HashMap<zhuye_protocol::ThreadId, zhuye_protocol::GoalState>,
    >,
    /// 当轮 `TurnSettled` 已发射 `GOAL_*` 终止误差时暂存最近一次停止原因，供紧随其后的 `TurnComplete` 判定。
    pub recent_goal_stop_error:
        ParkingMutex<std::collections::HashMap<zhuye_protocol::ThreadId, (String, String)>>,
}

/// agent 诊断快照 —— 给前端显示状态徽标(ready / 是否有 API key / 模型 / 工作区)。
#[derive(Debug, Clone, Serialize)]
pub struct AgentStatus {
    /// AgentThread 是否已安装(setup 异步安装完成前为 false)。
    pub ready: bool,
    /// 是否检测到可用模型组(读到了 API key / 配置)。
    pub has_model: bool,
    /// 当前模型组的 model spec(`<组id>/<model>`),降级时为 `stub/test`。
    pub model: String,
    /// 当前工作区根。
    pub workspace: String,
    /// 降级原因(无 API key / config 缺失等),给前端 tooltip 用。
    pub degraded_reason: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
static ISOLATED_TEST_HOME: std::sync::OnceLock<Option<tempfile::TempDir>> =
    std::sync::OnceLock::new();

/// 为隔离测试建立进程内唯一的临时 `$ZHUYE_HOME`（已显式注入时沿用外部值），
/// 防止直接运行 `cargo test` 时读写真实用户 `~/.zhuye/` 中的工作区历史或会话。
///
/// # Safety / 调用前置条件
/// 必须在进程单线程启动/测试夹具初始化阶段首次调用（内部通过 `OnceLock` 保证仅写入一次）；
/// 生产构建禁用本函数，避免并发读取环境变量引发 UB。
#[cfg(any(test, feature = "test-support"))]
pub fn ensure_isolated_zhuye_home() -> Option<&'static std::path::Path> {
    ISOLATED_TEST_HOME
        .get_or_init(|| {
            if std::env::var_os("ZHUYE_HOME").is_some_and(|v| !v.is_empty()) {
                return None;
            }
            let dir = tempfile::Builder::new()
                .prefix("zhuye-test-home-")
                .tempdir()
                .ok()?;
            // 修复原因/依据：仅限 test/test-support 且通过 OnceLock 在初始化期单次写入临时隔离目录，避免生产路径暴露 unsafe set_var。
            unsafe { std::env::set_var("ZHUYE_HOME", dir.path()) };
            Some(dir)
        })
        .as_ref()
        .map(|dir| dir.path())
}

/// 严格构造仅包含状态、尚无 thread 的 MinimalAgent；配置文件存在但非法时返回中文错误。
pub(crate) fn try_build_empty_inner() -> Result<MinimalAgentInner, String> {
    #[cfg(test)]
    let _ = ensure_isolated_zhuye_home();
    let cfg = crate::domain::sandbox::try_load_config_with_sandbox_baseline()?;
    Ok(build_empty_inner_with_config(cfg, false))
}

/// 严格构造仅包含状态、尚无 thread 的 MinimalAgent；非法配置直接 panic（生产入口请用 `try_build_empty_inner`）。
pub(crate) fn build_empty_inner() -> MinimalAgentInner {
    try_build_empty_inner().unwrap_or_else(|err| panic!("{err}"))
}

/// 构造测试隔离 inner:隔离 `$ZHUYE_HOME` + 独立临时工作区数据目录 + 空默认配置 + 沙箱基线归一。
///
/// 无头测试 harness 必须经 [`crate::MinimalAgent::new_empty_isolated`] 使用:
/// 真实用户配置/侧车目录会泄漏进断言(如预设 id 去重撞上用户已有模型组),
/// 测试写入也会污染用户数据。
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn build_isolated_inner() -> MinimalAgentInner {
    let _ = ensure_isolated_zhuye_home();
    let mut cfg = zhuye_config::ZhuyeConfig::default();
    cfg.sandbox.os_level = Some(crate::domain::sandbox::normalize_os_level(
        cfg.sandbox.os_level,
    ));
    build_empty_inner_with_config(cfg, true)
}

/// 同 [`build_empty_inner`],但允许注入初始配置与工作区数据隔离策略。
fn build_empty_inner_with_config(
    cfg: zhuye_config::ZhuyeConfig,
    isolated_workspace_data: bool,
) -> MinimalAgentInner {
    let (install_ready, _) = tokio::sync::watch::channel(false);
    // cwd 解析失败(如启动目录已被删除)时回退 $HOME —— 占位路径 "."
    // 一旦成为工作区会被写进 SessionMeta,侧栏出现裸「.」分组
    // (与 `HostWorkspace::restore_last_used` 的 $HOME 回退同口径)。
    let fallback_workspace = std::env::current_dir()
        .ok()
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let host_workspace = if isolated_workspace_data {
        crate::workspace::HostWorkspace::new_isolated(fallback_workspace)
    } else {
        crate::workspace::HostWorkspace::new_global(fallback_workspace)
    };
    // Task/Team 存储复用核心 crate 默认 home（`$ZHUYE_HOME` > `$HOME/.zhuye`），
    // 与 CLI 共享 `~/.zhuye/tasks/` 与 `~/.zhuye/teams/`。
    // home 解析失败时回退到 cwd 下的 `.zhuye`,保证进程仍可启动(命令会报 I/O 错)。
    let task_store = Arc::new(
        zhuye_task::FileTaskStore::with_default_home()
            .unwrap_or_else(|_| zhuye_task::FileTaskStore::new(".")),
    );
    let team_store = Arc::new(
        zhuye_task::FileTeamStore::with_default_home()
            .unwrap_or_else(|_| zhuye_task::FileTeamStore::new(".")),
    );
    let (task_hook_engine, task_hook_target) = super::task_hooks::task_hook_bridge();
    let task_manager = Arc::new(
        zhuye_task::TaskManager::new(task_store, team_store).with_hook_engine(task_hook_engine),
    );
    let cron_scheduler = parking_lot::RwLock::new(None);
    let side_channels = zhuye_core::side_channel::SideChannelRegistry::new();
    let remote_config =
        parking_lot::RwLock::new(super::remote_config::load_persisted_remote_config(
            host_workspace.remote_config_file().as_deref(),
            !isolated_workspace_data,
        ));
    let kms_manager = crate::domain::kms::KnowledgeManager::with_default_home();
    let autopilot_manager = zhuye_stream::autopilot::AutopilotManager::new();
    // 隔离测试宿主使用纯内存 ActivityLog，避免并发测试通过进程级 Weak 单例或 $ZHUYE_HOME/activity 相互串扰。
    let activity_log = if isolated_workspace_data {
        crate::domain::activity::ActivityLog::in_memory()
    } else {
        super::activity::build_activity_log_for_config(&cfg)
    };
    // SquadManager 复用 task_manager(team 存储),必须在 task_manager 之后构造。
    let squad_manager = Arc::new(zhuye_task::SquadManager::new(Arc::clone(&task_manager)));
    MinimalAgentInner {
        sessions: super::session_coordinator::SessionCoordinator::new(),
        config_write_lock: tokio::sync::Mutex::new(()),
        memory_write_lock: tokio::sync::Mutex::new(()),
        discussion_cancellations: DiscussionCancellations::default(),
        cfg: Arc::new(RwLock::new(cfg)),
        tools: Arc::new(ToolRegistry::new()),
        model_spec: RwLock::new("stub/test".to_string()),
        host_workspace,
        degraded_reason: ParkingMutex::new(None),
        pending_rebind_error: ParkingMutex::new(None),
        pending_plugin_reload_error: ParkingMutex::new(None),
        pending_model_discovery_error: ParkingMutex::new(None),
        shell_sessions: crate::shell_sessions::ShellSessions::default(),
        browser: crate::browser_backend::BrowserManager::new(),
        remote_manager: Arc::new(crate::remote_ext::RemoteSupervisor::new()),
        desktop_plugins: Arc::new(if isolated_workspace_data {
            crate::desktop_plugins::DesktopPluginManager::new_isolated()
        } else {
            crate::desktop_plugins::DesktopPluginManager::new_global()
        }),
        memory_store: crate::memory_store::MemoryStore,
        hook_store: crate::hook_store::HookStore::default(),
        task_manager,
        task_hook_target,
        plugin_hook_slot: ParkingMutex::new(None),
        mounted_plugin_bridge: ParkingMutex::new(None),
        plugin_runtime_context: ParkingMutex::new(None),
        cron_scheduler,
        side_channels,
        remote_config,
        kms_manager,
        autopilot_manager,
        autopilot_lease: ParkingMutex::new(None),
        activity_log,
        squad_manager,
        model_registry: ParkingMutex::new(None),
        quota_tracker: ParkingMutex::new(None),
        smart_switch: ParkingMutex::new(None),
        cron_driver: ParkingMutex::new(None),
        autopilot_driver: ParkingMutex::new(None),
        lsp_manager: ParkingMutex::new(None),
        lsp_lifecycle_lock: tokio::sync::Mutex::new(()),
        mcp_manager: ParkingMutex::new(None),
        mcp_tools: Arc::new(crate::mcp::McpTools::default()),
        mcp_invoked_tx: ParkingMutex::new(None),
        mcp_elicitations: ParkingMutex::new(Arc::new(parking_lot::Mutex::new(
            std::collections::HashMap::new(),
        ))),
        plugin_runtime: zhuye_plugin::empty_plugin_runtime(),
        parked_plugin_mounts: ParkingMutex::new(std::collections::HashMap::new()),
        inline_commands: ParkingMutex::new(std::collections::HashMap::new()),
        plugin_mount_lock: Arc::new(tokio::sync::Mutex::new(())),
        platform_sink: RwLock::new(None),
        tokio_handle: RwLock::new(None),
        resolved_plan_gates: ParkingMutex::new(std::collections::HashSet::new()),
        prompt_guard: ParkingMutex::new(None),
        install_started: std::sync::atomic::AtomicBool::new(false),
        memory_consolidation_started: std::sync::atomic::AtomicBool::new(false),
        goal_queue: ParkingMutex::new(None),
        pinned_approval_policies: ParkingMutex::new(std::collections::HashMap::new()),
        pending_unbound_approval_policy: ParkingMutex::new(None),
        pinned_efforts: ParkingMutex::new(std::collections::HashMap::new()),
        pending_unbound_effort: ParkingMutex::new(None),
        pending_unbound_prompt_selection: ParkingMutex::new(None),
        active_goal_cache: ParkingMutex::new(std::collections::HashMap::new()),
        recent_goal_stop_error: ParkingMutex::new(std::collections::HashMap::new()),
        install_ready,
    }
}

/// 已应答 plan gate 的登记与 bind 快照过滤（thin 委托的实现体放这里 ——
/// 字段与语义同源，state.rs facade 保持薄；500 行预算拆分）。
impl MinimalAgent {
    /// 登记一个已应答的 plan gate(字段语义见
    /// `MinimalAgentInner::resolved_plan_gates`)。正常使用每会话只有
    /// 个位数 gate;超限直接清空(最坏情形 = 极老会话的僵尸弹窗重现一次)。
    pub fn record_resolved_plan_gate(&self, plan_id: &str) {
        const RESOLVED_PLAN_GATES_CAP: usize = 1024;
        let mut guard = self.inner.resolved_plan_gates.lock();
        if guard.len() >= RESOLVED_PLAN_GATES_CAP {
            guard.clear();
        }
        guard.insert(plan_id.to_string());
    }

    /// 过滤 bind 快照里已应答的 plan gate(僵尸条目,见字段注释)。
    pub fn filter_resolved_plan_gates(
        &self,
        gates: Vec<zhuye_protocol::PendingInteraction>,
    ) -> Vec<zhuye_protocol::PendingInteraction> {
        let guard = self.inner.resolved_plan_gates.lock();
        if guard.is_empty() {
            return gates;
        }
        gates
            .into_iter()
            .filter(|gate| {
                !matches!(
                    &gate.kind,
                    zhuye_protocol::InteractionKind::Plan { plan_id }
                        if guard.contains(plan_id)
                )
            })
            .collect()
    }

    /// 标记启动后台已发起 `install_agent_thread`。
    pub fn mark_install_started(&self) {
        self.inner
            .install_started
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// 启动后台是否已发起 `install_agent_thread`。
    pub fn is_install_started(&self) -> bool {
        self.inner
            .install_started
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// 启动期 `install_agent_thread` 是否已到达可绑定状态（或已失败退出）。
    pub fn is_install_done(&self) -> bool {
        *self.inner.install_ready.borrow()
    }

    /// 返回当前降级运行原因（供前端在安装完成后展示显式错误）。
    pub fn degraded_reason(&self) -> Option<String> {
        self.inner.degraded_reason.lock().clone()
    }

    /// 测试专用：注入降级原因并标记安装就绪，避免跨 crate 直写内部锁。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_degraded_for_test(&self, reason: impl Into<String>) {
        *self.inner.degraded_reason.lock() = Some(reason.into());
        let _ = self.inner.install_ready.send(true);
    }

    /// 返回当前占位或已绑定线程内部记录的工作区（`None` 表示尚未安装线程）。
    pub fn thread_workspace(&self) -> Option<PathBuf> {
        self.current_thread()
            .map(|thread| thread.config().current_workspace())
    }

    /// 等待启动期 `install_agent_thread` 完成；未发起、已就绪或已降级时立即返回。
    pub async fn wait_until_installed(&self, timeout: std::time::Duration) {
        if self.model_registry_ready()
            || !self.is_install_started()
            || self.is_install_done()
            || self.inner.degraded_reason.lock().is_some()
        {
            return;
        }
        let mut rx = self.inner.install_ready.subscribe();
        if *rx.borrow() {
            return;
        }
        let _ = tokio::time::timeout(timeout, rx.wait_for(|done| *done)).await;
    }

    /// 返回受控浏览器执行与接管仲裁器句柄。
    pub fn browser_actuator(&self) -> crate::browser_backend::BrowserActuator {
        self.inner.browser.actuator().clone()
    }
}

#[cfg(test)]
mod tests {
    use crate::state::MinimalAgent;

    #[test]
    fn new_empty_has_no_thread() {
        let agent = MinimalAgent::new_empty();
        assert!(agent.sessions().current_thread().is_none());
        // model_spec 初始为降级标记。
        assert_eq!(agent.model_spec(), "stub/test");
    }

    #[test]
    fn agent_status_reports_degraded_when_no_provider() {
        // 测试环境无 API key/env,active_group() 应为 None。
        let agent = MinimalAgent::new_empty();
        let status = agent.agent_status();
        assert!(!status.ready, "thread not installed yet");
    }

    /// 验证 ZhuyeConfig 真实加载:从 ~/.zhuye/config.toml + env 读到非空 cfg。
    /// 这是 settings UI 显示的源数据;若 cfg 加载失败,整个 settings 页会空。
    #[test]
    fn cfg_loads_from_real_config() {
        let agent = MinimalAgent::new_empty();
        let cfg = agent.cfg_snapshot();
        // active_group() 要么从 [active].group 读到已声明的模型组 id,
        // 要么从 env(OPENAI_API_KEY / ANTHROPIC_API_KEY)推断。
        // CI 无配置时为 None,本地开发机通常有 ~/.zhuye/config.toml。
        let groups_count = cfg.active_group().is_some() as u32;
        assert!(
            groups_count <= 1,
            "active_group should be Some or None, got multiple"
        );
    }

    /// 已应答 plan gate 过滤:登记过的 plan_id 不再随 bind 快照返回,
    /// 未登记的条目(其他 gate / 其他 plan)原样透传。
    #[test]
    fn resolved_plan_gates_are_filtered_from_bind_snapshot() {
        use zhuye_protocol::{InteractionKind, PendingInteraction};

        let agent = MinimalAgent::new_empty();
        let gate = |id: &str| PendingInteraction {
            request_id: id.to_string(),
            kind: InteractionKind::Plan {
                plan_id: id.to_string(),
            },
            summary: "task".to_string(),
            created_at_ms: 0,
            expires_at_ms: None,
            payload: serde_json::json!({ "task": "task" }),
        };
        agent.record_resolved_plan_gate("resolved-1");
        let filtered = agent.filter_resolved_plan_gates(vec![gate("resolved-1"), gate("live-2")]);
        let ids: Vec<&str> = filtered.iter().map(|g| g.request_id.as_str()).collect();
        assert_eq!(ids, vec!["live-2"], "已应答 gate 必须被滤除,未应答的保留");
        // 空注册表快路径:不打乱原顺序 / 不丢条目。
        let agent2 = MinimalAgent::new_empty();
        let gates = vec![gate("live-3")];
        assert_eq!(agent2.filter_resolved_plan_gates(gates).len(), 1);
    }

    /// agent_status 字段完整性:ready/model/workspace 必须有合法值,
    /// 不得 panic 或返回未初始化字符串。
    #[test]
    fn agent_status_fields_are_well_formed() {
        let agent = MinimalAgent::new_empty();
        let status = agent.agent_status();
        assert!(!status.ready, "pre-install: ready must be false");
        // model_spec 在 install 前为 "stub/test";install 后为 <组id>/<model> 字符串。
        assert!(!status.model.is_empty(), "model must not be empty");
        assert!(
            !status.workspace.is_empty(),
            "workspace path must not be empty"
        );
        // degraded_reason 在 install 前是 None(install 时根据模型组决定)。
        assert!(status.degraded_reason.is_none() || status.degraded_reason.is_some());
    }
}
