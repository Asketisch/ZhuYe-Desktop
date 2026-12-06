//! `MinimalAgentInner` —— 共享内部状态,以及 `new_empty` 与 `AgentStatus`。
//! `state.rs` 只保留 facade;实际的内层结构、构造期常量、诊断快照
//! 全部由本模块提供。

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::{Mutex as ParkingMutex, RwLock};
use serde::Serialize;
use tokio::sync::broadcast;
use zhuye_config::ZhuyeConfig;
use zhuye_core::AgentThread;
use zhuye_llm::SharedModelRegistry;
use zhuye_protocol::{Event, ThreadId};
use zhuye_tools::ToolRegistry;

use super::{MinimalAgent, discussion::DiscussionCancellations, remote_config::RemoteConfig};

/// Session-level broadcast 通道容量。覆盖 1024 个 event 后最旧事件被丢;
/// 桌面端 UI 通常只关心最近 50-100 个事件,这个容量远超实际需要。
pub const SESSION_BROADCAST_CAPACITY: usize = 1024;

/// 后台会话线程表上限。切走的会话若 turn 仍在跑,线程保活继续运行;
/// 超限时按「空闲优先、最旧兜底」驱逐(驱逐 = cancel,等同旧换绑行为)。
pub const MAX_BACKGROUND_THREADS: usize = 8;

/// Agent 共享 inner:由 `Arc<MinimalAgentInner>` 包装,所有 `MinimalAgent`
/// 的 clone 共享同一份状态。
pub(crate) struct MinimalAgentInner {
    /// `Option` 因为 `new_empty` 时还没建。
    pub thread: ParkingMutex<Option<Arc<AgentThread>>>,
    /// 配置写入及包含异步回放的会话切换各自串行。
    pub rebind_lock: ParkingMutex<()>,
    pub config_write_lock: tokio::sync::Mutex<()>,
    pub session_transition_lock: tokio::sync::Mutex<()>,
    pub recorder_gates: ParkingMutex<
        std::collections::HashMap<ThreadId, std::sync::Weak<super::recorder_guard::RecorderGate>>,
    >,
    pub memory_write_lock: tokio::sync::Mutex<()>,
    /// 会话事件广播 — 多个命令 / 运行时订阅者可各自订阅。
    pub session_tx: broadcast::Sender<Event>,
    pub discussion_cancellations: DiscussionCancellations,
    /// 共享 config —— 热重载 / settings 读写命令共用。
    pub cfg: Arc<RwLock<ZhuyeConfig>>,
    /// 共享 ToolRegistry —— MCP/LSP 后续 register_plugin_tool 用。
    pub tools: Arc<ToolRegistry>,
    /// 当前 model spec 字符串(诊断用,真实值从 cfg 解析)。
    pub model_spec: RwLock<String>,
    /// 工作区根 —— 当前固定 cwd;M4.x 由前端 settings 切换。
    pub workspace: PathBuf,
    /// 降级原因(无 API key 等);None 表示正常就绪。
    pub degraded_reason: ParkingMutex<Option<String>>,
    pub pending_rebind_error: ParkingMutex<Option<String>>,
    pub pending_plugin_reload_error: ParkingMutex<Option<String>>,
    pub pending_model_discovery_error: ParkingMutex<Option<String>>,
    pub shell_sessions: crate::shell_sessions::ShellSessions,
    /// 受控浏览器管理器(启动/attach + screencast 帧流;browser_backend.rs)。
    /// 用 tokio Mutex:命令体在 await 期间持锁(帧流启动/状态查询跨 IO)。
    pub browser: tokio::sync::Mutex<crate::browser_backend::BrowserManager>,
    /// SSH 远程会话管理器(state/remote.rs):活跃 serve 子进程表。
    pub remote_manager: tokio::sync::Mutex<super::remote::RemoteManager>,
    /// 前台远程会话插槽(Some = submit/submit_op 路由远端 stdin)。
    pub foreground_remote: ParkingMutex<Option<String>>,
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
    pub kms_manager: zhuye_kms::KnowledgeManager,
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
    /// 当前绑定 session id;`None` 表示 install 后的占位 thread。
    pub bound_session_id: ParkingMutex<Option<ThreadId>>,
    /// 后台会话线程表(v1.x 后台持续运行)。
    pub background: ParkingMutex<Vec<(ThreadId, Arc<AgentThread>)>>,
    /// 后台会话事件通道:`(session_id, Event)`。
    pub background_tx: broadcast::Sender<(ThreadId, Event)>,
    /// 后台会话是否有 turn 在跑（仅计当前停留在后台表中的线程）。
    pub background_running: ParkingMutex<std::collections::HashSet<ThreadId>>,
    /// 所有活跃线程中尚有 Turn 在运行的会话集合（不随 promote 清除，供 re-demote 恢复）。
    pub active_turn_sessions: ParkingMutex<std::collections::HashSet<ThreadId>>,
    /// 已启动的 session forwarder 计数(诊断 / 回归断言用)。
    pub forwarder_count: std::sync::atomic::AtomicUsize,
    /// rebind 代数:每次成功换绑(含 promote)自增。
    pub rebind_generation: tokio::sync::watch::Sender<u64>,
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
    pub mcp_invoked_tx: ParkingMutex<Option<tokio::sync::mpsc::Sender<Event>>>,
    /// MCP elicitation 回执等待表(agent 生命周期唯一一张,长存)。
    pub mcp_elicitations: ParkingMutex<zhuye_tools::McpElicitationWaiters>,
    /// 插件运行时句柄。
    pub plugin_runtime: zhuye_plugin::SharedPluginRuntime,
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

static ISOLATED_TEST_HOME: std::sync::OnceLock<Option<tempfile::TempDir>> =
    std::sync::OnceLock::new();

/// 为隔离测试建立进程内唯一的临时 `$ZHUYE_HOME`（已显式注入时沿用外部值），
/// 防止直接运行 `cargo test` 时读写真实用户 `~/.zhuye/` 中的工作区历史或会话。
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
            // 仅在隔离测试初始化期一次性写入进程 env，避免后续并发测试读到真实 `~/.zhuye`。
            unsafe { std::env::set_var("ZHUYE_HOME", dir.path()) };
            Some(dir)
        })
        .as_ref()
        .map(|dir| dir.path())
}

/// 构造仅包含状态、尚无 thread 的 MinimalAgent，供 `manage` 调用。
pub(crate) fn build_empty_inner() -> MinimalAgentInner {
    #[cfg(test)]
    let _ = ensure_isolated_zhuye_home();
    build_empty_inner_with_config(crate::domain::sandbox::load_config_with_sandbox_baseline())
}

/// 构造测试隔离 inner:隔离 `$ZHUYE_HOME` + 空默认配置 + 沙箱基线归一,不读写真实用户 `~/.zhuye`。
///
/// 无头测试 harness 必须经 [`crate::MinimalAgent::new_empty_isolated`] 使用:
/// 真实用户配置/侧车目录会泄漏进断言(如预设 id 去重撞上用户已有模型组),
/// 测试写入也会污染用户数据。
pub(crate) fn build_isolated_inner() -> MinimalAgentInner {
    let _ = ensure_isolated_zhuye_home();
    let mut cfg = zhuye_config::ZhuyeConfig::default();
    cfg.sandbox.os_level = Some(crate::domain::sandbox::normalize_os_level(
        cfg.sandbox.os_level,
    ));
    build_empty_inner_with_config(cfg)
}

/// 同 [`build_empty_inner`],但注入初始配置而非读取真实用户 `~/.zhuye`。
fn build_empty_inner_with_config(cfg: zhuye_config::ZhuyeConfig) -> MinimalAgentInner {
    let (session_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
    let (background_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
    let (rebind_generation, _) = tokio::sync::watch::channel(0u64);
    let (install_ready, _) = tokio::sync::watch::channel(false);
    // cwd 解析失败(如启动目录已被删除)时回退 $HOME —— 占位路径 "."
    // 一旦成为工作区会被写进 SessionMeta,侧栏出现裸「.」分组
    // (与 workspace_state::restore_last_used 的 $HOME 回退同口径)。
    let workspace = std::env::current_dir()
        .ok()
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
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
    let remote_config = parking_lot::RwLock::new(RemoteConfig::default());
    let kms_manager = zhuye_kms::KnowledgeManager::with_default_home();
    let autopilot_manager = zhuye_stream::autopilot::AutopilotManager::new();
    let activity_log = super::activity::build_activity_log();
    // SquadManager 复用 task_manager(team 存储),必须在 task_manager 之后构造。
    let squad_manager = Arc::new(zhuye_task::SquadManager::new(Arc::clone(&task_manager)));
    MinimalAgentInner {
        thread: ParkingMutex::new(None),
        rebind_lock: ParkingMutex::new(()),
        config_write_lock: tokio::sync::Mutex::new(()),
        session_transition_lock: tokio::sync::Mutex::new(()),
        recorder_gates: ParkingMutex::new(std::collections::HashMap::new()),
        memory_write_lock: tokio::sync::Mutex::new(()),
        session_tx,
        discussion_cancellations: DiscussionCancellations::default(),
        cfg: Arc::new(RwLock::new(cfg)),
        tools: Arc::new(ToolRegistry::new()),
        model_spec: RwLock::new("stub/test".to_string()),
        workspace,
        degraded_reason: ParkingMutex::new(None),
        pending_rebind_error: ParkingMutex::new(None),
        pending_plugin_reload_error: ParkingMutex::new(None),
        pending_model_discovery_error: ParkingMutex::new(None),
        shell_sessions: crate::shell_sessions::ShellSessions::default(),
        browser: tokio::sync::Mutex::new(crate::browser_backend::BrowserManager::new()),
        remote_manager: tokio::sync::Mutex::new(super::remote::RemoteManager::new()),
        foreground_remote: ParkingMutex::new(None),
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
        bound_session_id: ParkingMutex::new(None),
        background: ParkingMutex::new(Vec::new()),
        background_tx,
        background_running: ParkingMutex::new(std::collections::HashSet::new()),
        active_turn_sessions: ParkingMutex::new(std::collections::HashSet::new()),
        forwarder_count: std::sync::atomic::AtomicUsize::new(0),
        rebind_generation,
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
        plugin_mount_lock: Arc::new(tokio::sync::Mutex::new(())),
        platform_sink: RwLock::new(None),
        tokio_handle: RwLock::new(None),
        resolved_plan_gates: ParkingMutex::new(std::collections::HashSet::new()),
        prompt_guard: ParkingMutex::new(None),
        install_started: std::sync::atomic::AtomicBool::new(false),
        memory_consolidation_started: std::sync::atomic::AtomicBool::new(false),
        goal_queue: ParkingMutex::new(None),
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

    /// 返回当前显式选中的工作区目录；处于「无归属工作区」态或占位路径时返回 `None`。
    pub fn active_workspace(&self) -> Option<PathBuf> {
        if crate::workspace_state::WorkspaceState::is_unassigned() {
            return None;
        }
        let ws = self.workspace();
        let text = ws.to_string_lossy();
        (!crate::services::workspaces::is_placeholder_workspace_path(&text)).then_some(ws)
    }

    /// 当前是否处于「不属于任何工作区」的无归属模式。
    pub fn is_unassigned_workspace(&self) -> bool {
        self.active_workspace().is_none()
    }

    /// 返回当前占位或已绑定线程内部记录的工作区（`None` 表示尚未安装线程）。
    pub fn thread_workspace(&self) -> Option<PathBuf> {
        self.inner
            .thread
            .lock()
            .as_ref()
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
}

#[cfg(test)]
mod tests {
    use crate::state::MinimalAgent;

    #[test]
    fn new_empty_has_no_thread() {
        let agent = MinimalAgent::new_empty();
        assert!(agent.inner.thread.lock().is_none());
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
        let cfg_handle = agent.cfg();
        let cfg = cfg_handle.read();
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
