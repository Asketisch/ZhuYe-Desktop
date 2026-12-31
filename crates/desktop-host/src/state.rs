//! `AppState` —— 真后端 facade：嵌入 `zhuye_core::AgentThread`，接真实 LLM 模型接入与内置工具集。
//! 实际实现位于 `state/` 各子模块；本文件只暴露 `MinimalAgent` 顶壳与 thin 委托方法。
use std::sync::Arc;

use tokio::sync::broadcast;
use zhuye_config::ZhuyeConfig;
use zhuye_protocol::{Event, RolloutRecorder, ThreadId};
use zhuye_tools::ToolRegistry;

pub(crate) use construct::{exec_tools, install, model_spec, thread_factory};
pub(crate) use governance::{permissions, sandbox, sandbox_writable};
pub(crate) use orchestration::{
    activity, autopilot, discussion, side_channel_forwarder, subagents, task_hooks,
};
pub(crate) use plugins::{plugin_hooks, plugin_status, prompt_guard, web_search};
pub use remote_config::{RemoteConfig, RemoteStatus, TailscaleTrustMode};
pub use remote_target::{
    RemoteTargetRef, RemoteTransportKind, TailscalePeerEndpoint, parse_tailscale_peer_key,
    tailscale_peer_key,
};

pub(crate) mod agent;
pub(crate) mod config_tx;
pub mod construct;
pub mod governance;
pub mod orchestration;
pub(crate) mod plugins;
pub(crate) mod quota;
pub(crate) mod reload;
pub(crate) mod remote;
pub(crate) mod remote_config;
pub(crate) mod remote_target;
pub(crate) mod session_coordinator;
pub(crate) mod submit;

pub use agent::AgentStatus;
pub use autopilot::AutopilotDriverHandle;
pub use session_coordinator::{GlobalEventTx, RemoteSessionSummary, ScopedSessionEvent};

/// 主结构:封装一个 `AgentThread` + session 级 broadcast + 共享 config/tools。
///
/// Clone 是廉价的(内部全 Arc/broadcast channel)。二段构造:`new_empty()` 在
/// 应用初始化同步阶段调用,`install_agent_thread()` 在异步运行时上下文里调用。
#[derive(Clone)]
pub struct MinimalAgent {
    pub(crate) inner: Arc<agent::MinimalAgentInner>,
}

impl MinimalAgent {
    /// 严格第一阶段构造：配置文件存在但语法/治理字段非法时返回中文错误，而非静默回退默认值。
    pub fn try_new_empty() -> Result<Self, String> {
        Ok(Self {
            inner: Arc::new(agent::try_build_empty_inner()?),
        })
    }

    /// 第一阶段:构造空的 MinimalAgent（严格加载配置，非法配置直接 panic；生产入口请用 `try_new_empty`）。
    pub fn new_empty() -> Self {
        Self {
            inner: Arc::new(agent::build_empty_inner()),
        }
    }

    /// 测试专用第一阶段:空默认配置隔离真实用户 `~/.zhuye`(详见 `agent::build_isolated_inner`)。
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_empty_isolated() -> Self {
        let inner = Arc::new(agent::build_isolated_inner());
        Self { inner }
    }

    /// 第二阶段:在异步运行时初始化阶段调用,真构造 AgentThread + 启动 forwarder。
    ///
    /// `async`:model spec 的解析可能要打模型组的模型清单端点
    /// (`model = "free"` 这类动态值),那是网络 I/O。
    pub async fn install_agent_thread(&self) {
        install::install_agent_thread(self).await;
    }

    /// 注入平台事件与调度桥接实现（生产环境在 setup/启动阶段注入一次）。
    pub fn set_platform_sink(&self, sink: Arc<dyn crate::HostPlatformSink>) {
        *self.inner.platform_sink.write() = Some(sink);
    }

    /// 取平台事件桥接句柄;`None` = 未注入(无头测试 / 尚未 setup)。
    pub fn platform_sink(&self) -> Option<Arc<dyn crate::HostPlatformSink>> {
        self.inner.platform_sink.read().clone()
    }

    /// 注入后台 Tokio 运行时句柄（供 GPUI 等非 Tokio 主线程调用方在任何线程派发后台任务）。
    pub fn set_tokio_handle(&self, handle: tokio::runtime::Handle) {
        *self.inner.tokio_handle.write() = Some(handle);
    }

    /// 启动 side-channel 终态事件补发任务，把引擎驱动完成事件转推至平台 sink。
    pub fn spawn_side_channel_forwarder(&self, sink: Arc<dyn crate::HostPlatformSink>) {
        side_channel_forwarder::spawn_side_channel_forwarder_with_sink(
            self,
            sink,
            &self.inner.side_channels,
        );
    }

    /// 测试专用：将 `$ZHUYE_HOME` 固定到隔离临时目录，防止测试污染宿主配置。
    #[cfg(any(test, feature = "test-support"))]
    pub fn ensure_isolated_zhuye_home_for_test() -> Option<&'static std::path::Path> {
        agent::ensure_isolated_zhuye_home()
    }

    /// 在宿主异步运行时上派发后台任务。
    pub fn spawn_task<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(sink) = self.platform_sink() {
            sink.spawn_task(Box::pin(fut));
        } else if let Some(handle) = self.inner.tokio_handle.read().clone() {
            handle.spawn(fut);
        } else {
            tokio::spawn(fut);
        }
    }

    /// 提交 Submission → 拿 per-turn `TurnHandle` → spawn 转发到 broadcast。
    ///
    /// 前台远程会话插槽置位时整条路由到远端 serve 的 stdin
    /// (`state/remote.rs`),本地 AgentThread 不参与。
    pub async fn submit(&self, submission: zhuye_protocol::Submission) -> anyhow::Result<()> {
        if let Some(sid) = self.inner.sessions.foreground_remote() {
            return remote::submit_to_session(self, &sid, submission).await;
        }
        submit::submit(self, submission).await
    }

    /// 投递一个非 `UserInput` 的 `Op`(compact / rewind / approval / plan / effort /
    /// permission / ask_user 等)。自动生成 submission id。
    pub async fn submit_op(&self, op: zhuye_protocol::Op) -> anyhow::Result<String> {
        submit::submit_op(self, op).await
    }

    pub async fn submit_op_and_check_error(
        &self,
        op: zhuye_protocol::Op,
    ) -> anyhow::Result<String> {
        submit::submit_op_and_check_error(self, op).await
    }

    /// 订阅 session 级 broadcast。
    pub fn subscribe_session(&self) -> broadcast::Receiver<Event> {
        self.inner.sessions.subscribe_session()
    }

    /// 订阅后台会话 broadcast (`(session_id, Event)`)。
    pub fn subscribe_background(&self) -> broadcast::Receiver<(ThreadId, Event)> {
        self.inner.sessions.subscribe_background()
    }

    /// 订阅统一 FIFO 作用域事件流（带来源会话 `session_id: Option<Arc<str>>`）。
    pub fn subscribe_scoped_events(&self) -> broadcast::Receiver<ScopedSessionEvent> {
        self.inner.sessions.subscribe_scoped_events()
    }

    /// 会话广播发送方句柄（MCP/LSP 生命周期事件反向推送用）。
    pub fn session_tx(&self) -> broadcast::Sender<Event> {
        self.inner.sessions.session_tx()
    }

    /// 宿主机级全球事件发送方句柄（同步写统一作用域通道与兼容前台通道）。
    pub fn global_event_tx(&self) -> GlobalEventTx {
        self.inner.sessions.global_event_tx()
    }

    /// 统一会话生命周期协调器（仅供 `crates/desktop-host` 内部子模块与服务调用）。
    pub(crate) fn sessions(&self) -> &session_coordinator::SessionCoordinator {
        &self.inner.sessions
    }

    /// 当前前台是否处于远程 SSH 工作区或会话模式（含未绑定激活远端目录与断线可恢复会话）。
    pub fn is_foreground_remote(&self) -> bool {
        self.inner.sessions.foreground_remote().is_some()
            || self.inner.sessions.foreground_remote_workspace().is_some()
    }

    /// 当前前台已绑定远程 SSH 会话 ID（未绑定激活远端工作区态返回 `None`）。
    pub fn foreground_remote_session(&self) -> Option<String> {
        self.inner.sessions.foreground_remote_session()
    }

    /// 当前前台 SSH 远程工作区对应的 `(host_name, remote_cwd)`（含未绑定目标远端目录）。
    pub fn foreground_remote_workspace(&self) -> Option<(String, String)> {
        self.inner.sessions.foreground_remote_workspace()
    }

    /// 返回进程内已追踪的 SSH 远程会话摘要快照（按 `started_at` 倒序）。
    pub fn remote_session_summaries(&self) -> Vec<RemoteSessionSummary> {
        self.inner.sessions.remote_session_summaries()
    }

    /// 查询指定远程会话 ID 对应的 `(host_name, remote_cwd)`。
    pub fn remote_session_workspace(&self, sid: &str) -> Option<(String, String)> {
        self.inner.sessions.remote_session_workspace(sid)
    }

    /// 获取会话过渡串行锁（创建、绑定、删除、归档、工作区切换、插件重载共享）。
    pub(crate) async fn lock_session_transition(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.sessions.lock_transition().await
    }

    /// 当前前台 `AgentThread` 句柄快照。
    pub(crate) fn current_thread(&self) -> Option<Arc<zhuye_core::AgentThread>> {
        self.inner.sessions.current_thread()
    }

    pub fn register_discussion_cancellation(&self) -> (u64, tokio_util::sync::CancellationToken) {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let token = tokio_util::sync::CancellationToken::new();
        self.inner
            .discussion_cancellations
            .lock()
            .insert(id, token.clone());
        (id, token)
    }

    /// 讨论结束时移除登记；未登记的 id 幂等返回。
    pub fn remove_discussion_cancellation(&self, id: u64) {
        self.inner.discussion_cancellations.lock().remove(&id);
    }

    /// 取消所有仍在运行的讨论，返回已触发的数量。
    pub fn cancel_discussions(&self) -> usize {
        let tokens = self.inner.discussion_cancellations.lock();
        let count = tokens.len();
        for token in tokens.values() {
            token.cancel();
        }
        count
    }

    /// 中断**当前回合** —— 提交 `Op::Interrupt`(回合粒度)。
    ///
    /// ⚠️ 不要直接取消 `AgentThread::cancel_token()`:那是**会话级**令牌,
    /// 取消它等于 `Op::Shutdown` —— 会话就此报废,后续每次提交都被立刻
    /// 取消。核心的 `Op::Interrupt` 只取消**在飞回合**的令牌。
    pub async fn interrupt(&self) -> anyhow::Result<String> {
        submit::interrupt(self).await
    }

    /// 返回当前 AgentThread 的 cancel token(`install_agent_thread` 之前为 None)。
    /// 暴露给测试代码断言 cancel 状态 —— submodule 升级后 `inner` 字段不可见,
    /// 加此公开 getter 替代私有字段访问。
    pub fn cancel_token(&self) -> Option<tokio_util::sync::CancellationToken> {
        self.current_thread().map(|t| t.cancel_token().clone())
    }

    /// 诊断接口:返回当前 model spec (供前端 settings UI 显示)。
    pub fn model_spec(&self) -> String {
        self.inner.model_spec.read().clone()
    }

    /// 目标模式的**权威状态**快照 —— 跑到第几轮 / LM 判定 / 累计 token /
    /// 被什么卡住。`None` = 没有活跃目标。
    ///
    /// 目标模式**没有协议事件** —— GUI 此前只能靠前端投影(`goalActive`)
    /// 猜「是否活跃」,投影在会话切换 / 后端 rebind 后就会与真实状态脱节。
    /// 上游把 `GoalController` 放进会话级共享槽后,这里能读到真值。
    pub fn goal_snapshot(&self) -> Option<zhuye_protocol::GoalState> {
        self.current_thread().and_then(|t| t.goal_snapshot())
    }

    /// 诊断快照:供前端显示状态徽标。
    pub fn agent_status(&self) -> AgentStatus {
        let thread = self.current_thread();
        let thread_ready = thread.as_ref().is_some_and(|thread| {
            !thread.cancel_token().is_cancelled() && !thread.submission_sender().is_closed()
        });
        // 占位线程没有绑定会话，显示下一次绑定将使用的配置；已绑定
        // 会话则显示线程实际模型，即使新配置重绑失败也不会误报。
        let model = thread
            .as_ref()
            .filter(|thread| thread.config().session_id.is_some())
            .map_or_else(
                || self.model_spec(),
                |thread| thread.config().current_model(),
            );
        let has_model = model != "stub/test";
        AgentStatus {
            ready: thread_ready,
            has_model,
            model,
            workspace: self.workspace().display().to_string(),
            degraded_reason: self.inner.degraded_reason.lock().clone(),
        }
    }

    /// 返回当前共享配置只读快照（禁止跨模块直接取得写锁；配置修改须走 `services::config` 事务）。
    pub fn cfg_snapshot(&self) -> ZhuyeConfig {
        self.inner.cfg.read().clone()
    }

    /// 借用当前配置只读视图执行零拷贝读取。
    pub fn read_cfg<R>(&self, f: impl FnOnce(&ZhuyeConfig) -> R) -> R {
        f(&self.inner.cfg.read())
    }

    /// 测试专用：直接覆写内存配置快照（仅用于单元测试夹具预置）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cfg_for_test(&self, mut cfg: ZhuyeConfig) {
        cfg.sandbox.os_level = Some(crate::domain::sandbox::normalize_os_level(
            cfg.sandbox.os_level,
        ));
        *self.inner.cfg.write() = cfg;
    }

    /// 测试专用：写入实例隔离目录下的 `model-providers-ui.json` 侧车夹具。
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_providers_catalog_for_test(
        &self,
        catalog: crate::services::models::ModelProvidersUiCatalog,
    ) {
        let path = self.inner.host_workspace.providers_catalog_path();
        catalog
            .save_to(&path)
            .expect("save isolated providers catalog fixture");
    }

    /// 共享 ToolRegistry(MCP/LSP 后续 register_plugin_tool、tool 列表命令用)。
    pub fn tools(&self) -> Arc<ToolRegistry> {
        Arc::clone(&self.inner.tools)
    }

    /// 插件运行时句柄(submit 边界展开 `/plugin:*` 命令用;内层 `None`
    /// = 未挂载,展开直通)。挂载由 `state/plugins.rs` 在真实会话 rebind
    /// 时异步完成。
    pub fn plugin_runtime(&self) -> zhuye_plugin::SharedPluginRuntime {
        self.inner.plugin_runtime.clone()
    }

    /// Task/Team 管理器(供多 agent 命令面调用)。
    pub fn task_manager(&self) -> Arc<zhuye_task::TaskManager> {
        Arc::clone(&self.inner.task_manager)
    }

    /// Cron 调度器句柄。
    pub fn cron_scheduler(&self) -> Option<zhuye_stream::cron::CronScheduler> {
        self.inner.cron_scheduler.read().clone()
    }

    /// Side-channel registry 句柄(进程级共享,与 driver 同一份 Arc)。
    pub fn side_channel_registry(&self) -> zhuye_core::side_channel::SideChannelRegistry {
        self.inner.side_channels.clone()
    }

    /// 远程模式配置：host + port + auth_token + auto_connect。
    pub fn remote_config(&self) -> RemoteConfig {
        self.inner.remote_config.read().clone()
    }

    /// 写入远程配置（覆盖式并持久化至 `remote.toml` / 密库）。返回更新后的配置。
    pub fn set_remote_config(&self, cfg: RemoteConfig) -> RemoteConfig {
        let path = self.inner.host_workspace.remote_config_file();
        let save_secret = !self.inner.host_workspace.is_isolated();
        if let Err(err) =
            remote_config::save_persisted_remote_config(&cfg, path.as_deref(), save_secret)
        {
            tracing::warn!(error = %err, "持久化 remote.toml 失败");
        }
        *self.inner.remote_config.write() = cfg.clone();
        cfg
    }

    /// KMS 知识库管理器。
    pub fn kms_manager(&self) -> &crate::domain::kms::KnowledgeManager {
        &self.inner.kms_manager
    }

    /// Autopilot 管理器。
    pub fn autopilot_manager(&self) -> &zhuye_stream::autopilot::AutopilotManager {
        &self.inner.autopilot_manager
    }

    /// 当前绑定会话的 recorder；讨论 transcript 等外部编排结果复用它。
    pub fn session_recorder(&self) -> Option<Arc<dyn RolloutRecorder>> {
        self.current_thread().and_then(|thread| {
            thread
                .config()
                .m4
                .as_ref()
                .and_then(|m4| m4.recorder.clone())
        })
    }

    /// Activity 日志管理器。
    pub fn activity_log(&self) -> Arc<crate::domain::activity::ActivityLog> {
        Arc::clone(&self.inner.activity_log)
    }

    /// Squad 管理器:复用 task_manager 的 team 存储。
    pub fn squad_manager(&self) -> Arc<zhuye_task::SquadManager> {
        Arc::clone(&self.inner.squad_manager)
    }

    /// 当前后端 AgentThread 绑定的 session id (`None` = 尚未绑定或仍在 install 占位线程)。
    pub fn bound_session_id(&self) -> Option<zhuye_protocol::ThreadId> {
        self.inner.sessions.bound_session_id()
    }

    /// v1.x:共享 ModelRegistry 是否已构建(模型组/degraded 分支后)。
    pub fn model_registry_ready(&self) -> bool {
        self.inner.model_registry.lock().is_some()
    }

    /// 返回指定模型组当前仍处于活跃冷却期的原因列表（无 registry 或未冷却返回空）。
    pub fn group_cooldown_reasons(&self, group: &str) -> Vec<zhuye_llm::CooldownReason> {
        let Some(registry) = self.inner.model_registry.lock().clone() else {
            return Vec::new();
        };
        let now = std::time::Instant::now();
        registry
            .cooldown_entries(group)
            .into_iter()
            .filter(|(_, entry)| entry.is_active(now))
            .map(|(_, entry)| entry.reason)
            .collect()
    }

    /// 构造 scheduler + 启动 driver(30s tick),返回 `(scheduler, driver_handle)`。
    pub fn spawn_cron_scheduler(
        &self,
        sender: tokio::sync::mpsc::Sender<zhuye_protocol::Submission>,
    ) -> (
        zhuye_stream::cron::CronScheduler,
        zhuye_stream::cron::CronDriverHandle,
    ) {
        let existing = self.inner.cron_scheduler.read().clone();
        let mut scheduler = existing.unwrap_or_else(|| {
            let store = zhuye_config::paths::data_path_or_relative(&["cron", "schedules.json"]);
            zhuye_stream::cron::CronScheduler::new(None, zhuye_protocol::ThreadId::new())
                .with_store(store)
        });
        scheduler.rebind_sender(Some(sender));
        let driver = scheduler.clone();
        let driver_handle = driver.start(30);
        (scheduler, driver_handle)
    }

    // ====== 各领域 domain API ======

    /// 列出所有 scope 下的 memory entry。
    pub fn list_memory(&self) -> anyhow::Result<Vec<crate::memory_store::MemoryEntry>> {
        self.inner
            .memory_store
            .list(&self.workspace(), &self.active_agent())
    }

    /// 新增 memory entry。向对应 scope 的 `MEMORY.md` 追加
    /// `## <key>\n<value>`。
    pub fn add_memory(
        &self,
        scope: String,
        key: String,
        value: String,
        replace_document: bool,
        create_only: bool,
        expected_value: Option<String>,
    ) -> anyhow::Result<()> {
        self.inner.memory_store.add(
            &scope,
            &key,
            &value,
            &self.workspace(),
            &self.active_agent(),
            replace_document,
            create_only,
            expected_value.as_deref(),
        )
    }

    /// 删除 memory entry,移除对应的 `## <key>` 块。
    pub fn remove_memory(
        &self,
        scope: String,
        key: String,
        replace_document: bool,
        expected_value: Option<String>,
    ) -> anyhow::Result<()> {
        self.inner.memory_store.remove(
            &scope,
            &key,
            &self.workspace(),
            &self.active_agent(),
            replace_document,
            expected_value.as_deref(),
        )
    }
}
