//! 实例级会话生命周期协调器 —— 收拢绑定会话、前台/后台线程表、转发分流、门控锁与录制闸门。
//!
//! 原先分散在 `MinimalAgentInner` 中的 13 个零散字段与 `rebind.rs`、`session.rs`、
//! `recorder_guard.rs` 统一收敛至此单一内聚模块：
//! - 前台会话槽 (`thread` + `bound_session_id`) 与后台保活线程表 (`background`)
//! - 活跃 turn / 后台运行跟踪 (`active_turn_sessions` + `background_running`)
//! - 串行互斥 (`transition_lock` + `rebind_lock`) 与 `rebind_generation` 代数通知
//! - `session_tx` / `background_tx` 广播及单线程单转发器计数 (`forwarder_count`)
//! - 会话删除/归档与写入排他闸门 (`recorder_gates`)
//! - 远程前台会话插槽 (`foreground_remote`)

pub(crate) mod background;
pub(crate) mod rebind;
pub(crate) mod recorder_guard;
pub(crate) mod remote_meta;
pub(crate) mod unbind;

pub use remote_meta::RemoteSessionSummary;

#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod rebind_tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Weak};

use parking_lot::Mutex as ParkingMutex;
use tokio::sync::{broadcast, watch};
use zhuye_core::AgentThread;
use zhuye_llm::ChatMessage;
use zhuye_protocol::{Event, PendingInteraction, PermissionMode, ThreadId};

use super::MinimalAgent;
use recorder_guard::RecorderGate;

/// Session-level broadcast 通道容量。
pub const SESSION_BROADCAST_CAPACITY: usize = 1024;
/// 统一作用域事件通道容量（汇聚前台与后台会话及宿主全局事件）。
pub const SCOPED_BROADCAST_CAPACITY: usize = 4096;

/// 带来源会话标识的事件信封（宿主 -> 前端窗口唯一事实源）。
#[derive(Debug, Clone)]
pub struct ScopedSessionEvent {
    /// 事件归属会话 ID（与前端 `loaded_session_id` 字符串形式一致）；宿主机全局或占位事件为 `None`。
    pub session_id: Option<Arc<str>>,
    /// 原始协议事件载荷。
    pub event: Event,
}

/// 宿主级全球事件发送句柄：同时投递至兼容 `session_tx` 与统一 `scoped_tx(session_id: None)`。
#[derive(Clone, Debug)]
pub struct GlobalEventTx {
    session_tx: broadcast::Sender<Event>,
    scoped_tx: Option<broadcast::Sender<ScopedSessionEvent>>,
}

/// 全局广播通道无任何活跃订阅者时的轻量零字节错误。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoGlobalReceiversError;

impl std::fmt::Display for NoGlobalReceiversError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no active receivers on global event broadcast")
    }
}

impl std::error::Error for NoGlobalReceiversError {}

impl GlobalEventTx {
    /// 发送一条宿主机级全局事件，并镜像到兼容旧通道；任一通道存在订阅者即视为送达。
    pub fn send(&self, event: Event) -> Result<usize, NoGlobalReceiversError> {
        let scoped_rx = self
            .scoped_tx
            .as_ref()
            .and_then(|tx| {
                tx.send(ScopedSessionEvent {
                    session_id: None,
                    event: event.clone(),
                })
                .ok()
            })
            .unwrap_or(0);
        let legacy_rx = self.session_tx.send(event).unwrap_or(0);
        let total = scoped_rx + legacy_rx;
        if total > 0 {
            Ok(total)
        } else {
            Err(NoGlobalReceiversError)
        }
    }
}

impl From<broadcast::Sender<Event>> for GlobalEventTx {
    fn from(session_tx: broadcast::Sender<Event>) -> Self {
        Self {
            session_tx,
            scoped_tx: None,
        }
    }
}

/// 后台会话线程表上限。切走的会话保留后台运行；超限按「空闲优先、最旧兜底」驱逐。
pub const MAX_BACKGROUND_THREADS: usize = 8;

/// 热切换同步到后台保活线程的参数包。
///
/// 修复依据：原实现把 8 个参数平铺进 `sync_background_model_hot_switch`，触发
/// clippy::too_many_arguments（8/7 被清单级 `clippy::all = "deny"` 拒绝）；
/// 参数收敛进本结构体，不以 `#[allow]` 掩盖。
pub(crate) struct BackgroundHotSwitchParams<'a> {
    /// 热切换后的模型 spec。
    pub model_spec: &'a str,
    /// 上下文窗口覆盖表（按最终模型生效）。
    pub context_window_overrides: &'a HashMap<String, u32>,
    /// 路由策略。
    pub policy: &'a Arc<zhuye_llm::RoutingPolicy>,
    /// 思考强度与模型路由映射。
    pub effort_model_routes: &'a HashMap<zhuye_protocol::ReasoningEffortMirror, String>,
    /// 压缩触发 token 阈值。
    pub compact_trigger_tokens: Option<u32>,
    /// 压缩触发窗口比例。
    pub compact_trigger_ratio: Option<f32>,
    /// 是否同步路由策略与思考强度路由。
    pub sync_routing: bool,
}

/// 合并管理后台保活线程、运行态标志与活跃 turn 集合，单一互斥锁消除多锁交叉死锁。
#[derive(Default)]
pub(super) struct BackgroundState {
    pub(super) threads: Vec<(ThreadId, Arc<AgentThread>)>,
    pub(super) running: HashSet<ThreadId>,
    pub(super) active_turns: HashSet<ThreadId>,
}

/// 挂在 [`super::agent::MinimalAgentInner`] 上的统一会话生命周期协调器。
pub(crate) struct SessionCoordinator {
    pub(super) thread: ParkingMutex<Option<Arc<AgentThread>>>,
    pub(super) rebind_lock: ParkingMutex<()>,
    pub(super) transition_lock: tokio::sync::Mutex<()>,
    pub(super) recorder_gates: ParkingMutex<HashMap<ThreadId, Weak<RecorderGate>>>,
    pub(super) bound_session_id: ParkingMutex<Option<ThreadId>>,
    pub(super) bg_state: ParkingMutex<BackgroundState>,
    pub(super) forwarder_count: AtomicUsize,
    pub(super) rebind_generation: watch::Sender<u64>,
    pub(super) foreground_remote: ParkingMutex<Option<String>>,
    pub(super) foreground_remote_ws: ParkingMutex<Option<(String, String)>>,
    pub(super) remote_sessions_meta: ParkingMutex<HashMap<String, RemoteSessionSummary>>,
    pub(super) live_previews:
        ParkingMutex<HashMap<ThreadId, crate::remote_ext::live_preview::InFlightTurnPreview>>,
    /// 宿主经 `submit` 正在转发的 submission id。会话广播里同 id 的 Error 由 per-turn 通道送达，这里跳过以免双发；Goal 续跑等非宿主提交的 Error 不在此集合，必须放行。
    pub(super) host_submitted_ids: ParkingMutex<HashSet<String>>,
    pub(super) session_tx: broadcast::Sender<Event>,
    pub(super) background_tx: broadcast::Sender<(ThreadId, Event)>,
    pub(super) scoped_tx: broadcast::Sender<ScopedSessionEvent>,
}

impl SessionCoordinator {
    pub(crate) fn new() -> Self {
        let (session_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
        let (background_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
        let (scoped_tx, _) = broadcast::channel(SCOPED_BROADCAST_CAPACITY);
        let (rebind_generation, _) = watch::channel(0u64);
        Self {
            thread: ParkingMutex::new(None),
            rebind_lock: ParkingMutex::new(()),
            transition_lock: tokio::sync::Mutex::new(()),
            recorder_gates: ParkingMutex::new(HashMap::new()),
            bound_session_id: ParkingMutex::new(None),
            bg_state: ParkingMutex::new(BackgroundState::default()),
            forwarder_count: AtomicUsize::new(0),
            rebind_generation,
            foreground_remote: ParkingMutex::new(None),
            foreground_remote_ws: ParkingMutex::new(None),
            remote_sessions_meta: ParkingMutex::new(HashMap::new()),
            live_previews: ParkingMutex::new(HashMap::new()),
            host_submitted_ids: ParkingMutex::new(HashSet::new()),
            session_tx,
            background_tx,
            scoped_tx,
        }
    }

    /// 登记宿主正在转发的 submission，供会话广播去重。
    pub(crate) fn note_host_submission(&self, sub_id: &str) {
        self.host_submitted_ids.lock().insert(sub_id.to_string());
    }

    /// 该 submission 是否由宿主 `submit` 通道转发。
    pub(crate) fn is_host_submission(&self, sub_id: &str) -> bool {
        self.host_submitted_ids.lock().contains(sub_id)
    }

    /// 获取会话生命周期过渡串行锁（创建、绑定、删除、归档、重绑定共享）。
    pub(crate) async fn lock_transition(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.transition_lock.lock().await
    }

    /// 当前前台 `AgentThread` 句柄快照。
    pub(crate) fn current_thread(&self) -> Option<Arc<AgentThread>> {
        self.thread.lock().clone()
    }

    /// 获取当前绑定会话的 `PermissionMode`（无绑定线程时返回 `None`）。
    pub(crate) fn current_permission_mode(&self) -> Option<PermissionMode> {
        self.thread
            .lock()
            .as_ref()
            .map(|thread| thread.config().permission_mode())
    }

    /// 返回当前前台线程的挂起人机交互快照。
    pub(crate) fn pending_interactions(&self) -> Vec<PendingInteraction> {
        self.thread
            .lock()
            .as_ref()
            .map(|thread| thread.pending_interactions())
            .unwrap_or_default()
    }

    /// 安装阶段写入占位 `AgentThread`。
    pub(crate) fn install_placeholder_thread(&self, thread: Arc<AgentThread>) {
        *self.thread.lock() = Some(thread);
    }

    /// 当前前台绑定的 `ThreadId`（`None` = 尚未绑定真实会话）。
    pub(crate) fn bound_session_id(&self) -> Option<ThreadId> {
        *self.bound_session_id.lock()
    }

    /// 订阅前台 session broadcast。
    pub(crate) fn subscribe_session(&self) -> broadcast::Receiver<Event> {
        self.session_tx.subscribe()
    }

    /// 订阅后台 `(ThreadId, Event)` broadcast。
    pub(crate) fn subscribe_background(&self) -> broadcast::Receiver<(ThreadId, Event)> {
        self.background_tx.subscribe()
    }

    /// 订阅带会话归属作用域的统一 FIFO 事件流。
    pub(crate) fn subscribe_scoped_events(&self) -> broadcast::Receiver<ScopedSessionEvent> {
        self.scoped_tx.subscribe()
    }

    /// 获取前台广播发送方句柄。
    pub(crate) fn session_tx(&self) -> broadcast::Sender<Event> {
        self.session_tx.clone()
    }

    /// 获取宿主机级全球事件发送句柄（同步投递到作用域通道与兼容前台通道）。
    pub(crate) fn global_event_tx(&self) -> GlobalEventTx {
        GlobalEventTx {
            session_tx: self.session_tx.clone(),
            scoped_tx: Some(self.scoped_tx.clone()),
        }
    }

    /// 发送宿主机级全局事件（镜像到统一作用域通道 `session_id: None` 与兼容 `session_tx`）。
    pub(crate) fn emit_session_event(&self, event: Event) {
        let _ = self.scoped_tx.send(ScopedSessionEvent {
            session_id: None,
            event: event.clone(),
        });
        let _ = self.session_tx.send(event);
    }

    /// 发送仅后台语义的合成生命周期事件（镜像到统一作用域通道与 `background_tx`）。
    pub(crate) fn emit_background_event(&self, sid: ThreadId, event: Event) {
        let scoped_sid: Arc<str> = Arc::from(sid.to_string());
        let _ = self.scoped_tx.send(ScopedSessionEvent {
            session_id: Some(scoped_sid),
            event: event.clone(),
        });
        let _ = self.background_tx.send((sid, event));
    }

    /// 线程事件统一分流出口：统一通道单次投递带 `sid` 事件，同时维护旧前后台通道兼容。
    pub(crate) fn emit_scoped_thread_event(
        &self,
        sid: Option<ThreadId>,
        is_foreground: bool,
        event: Event,
    ) {
        let scoped_sid = sid.map(|id| Arc::<str>::from(id.to_string()));
        let _ = self.scoped_tx.send(ScopedSessionEvent {
            session_id: scoped_sid,
            event: event.clone(),
        });
        if is_foreground {
            let _ = self.session_tx.send(event);
        } else if let Some(sid) = sid {
            let _ = self.background_tx.send((sid, event));
        }
    }

    /// 远端会话事件统一分流出口：始终标注远端 `sid` 进入统一作用域通道。
    pub(crate) fn emit_scoped_remote_event(&self, sid: &str, is_foreground: bool, event: Event) {
        let _ = self.scoped_tx.send(ScopedSessionEvent {
            session_id: Some(Arc::from(sid)),
            event: event.clone(),
        });
        if is_foreground {
            let _ = self.session_tx.send(event);
        } else if let Ok(tid) = ThreadId::parse_str(sid) {
            let _ = self.background_tx.send((tid, event));
        }
    }

    /// 当前前台远程会话 id。
    pub(crate) fn foreground_remote(&self) -> Option<String> {
        self.foreground_remote.lock().clone()
    }

    /// 当前前台远程工作区 `(host_name, remote_cwd)`（含未绑定激活远程会话槽时的目标远程目录）。
    pub(crate) fn foreground_remote_workspace(&self) -> Option<(String, String)> {
        self.foreground_remote_ws.lock().clone()
    }

    /// 设置前台远程会话 id（切回本地时传 `None`，同步清空远程工作区槽）。
    pub(crate) fn set_foreground_remote(&self, sid: Option<String>) {
        if sid.is_none() {
            *self.foreground_remote_ws.lock() = None;
        }
        *self.foreground_remote.lock() = sid;
    }

    /// 仅当前台远程插槽仍指向 `sid` 时更新。
    pub(crate) fn set_foreground_remote_if(&self, sid: &str, value: Option<String>) {
        let mut slot = self.foreground_remote.lock();
        if slot.as_deref() == Some(sid) {
            if value.is_none() {
                *self.foreground_remote_ws.lock() = None;
            }
            *slot = value;
        }
    }

    /// 订阅重绑代数 watch 通道（用于检测插件挂载等待期间会话已切走）。
    pub(crate) fn subscribe_rebind_generation(&self) -> watch::Receiver<u64> {
        self.rebind_generation.subscribe()
    }

    /// 获取或创建指定会话的 rollout 写入排他闸门。
    pub(crate) fn gate_for(&self, id: ThreadId) -> Arc<RecorderGate> {
        recorder_guard::gate_for(self, id)
    }

    /// 停用指定会话（前台或后台线程取消 + 后台表摘除 + 写入闸门关闭），调用方须持有过渡锁。
    pub(crate) async fn deactivate_session(
        &self,
        agent: &MinimalAgent,
        id: ThreadId,
    ) -> Option<PermissionMode> {
        recorder_guard::deactivate_session(self, agent, id).await
    }

    /// 将当前 `AgentThread` 换绑到指定会话（复用后台暖线程或重建）。
    pub(crate) fn rebind(
        &self,
        agent: &MinimalAgent,
        sid: ThreadId,
        preload: Vec<ChatMessage>,
        initial_mode: Option<PermissionMode>,
    ) -> anyhow::Result<()> {
        rebind::rebind_session(self, agent, sid, preload, initial_mode)
    }

    /// 恢复历史会话:把 `SessionLedger` 水合投影接入换绑后的线程
    /// (prompt 快照 / 污点 / 动态清单 / 未决工具执行统一恢复)。
    pub(crate) fn rebind_with_recovery(
        &self,
        agent: &MinimalAgent,
        sid: ThreadId,
        hydrated: zhuye_core::HydratedSession,
        initial_mode: Option<PermissionMode>,
    ) -> anyhow::Result<()> {
        rebind::rebind_session_with_recovery(self, agent, sid, hydrated, initial_mode)
    }

    /// 强制重绑当前会话（跳过同 id 短路并清理滞留旧配置的后台线程）。
    pub(crate) fn rebind_forced(
        &self,
        agent: &MinimalAgent,
        sid: ThreadId,
        preload: Vec<ChatMessage>,
        initial_mode: Option<PermissionMode>,
    ) -> anyhow::Result<()> {
        rebind::rebind_session_forced(self, agent, sid, preload, initial_mode)
    }

    /// 强制重绑当前会话，同时注入旧线程的提示词选择与需保活的 Goal 状态。
    pub(crate) fn rebind_forced_with_restore(
        &self,
        agent: &MinimalAgent,
        sid: ThreadId,
        preload: Vec<ChatMessage>,
        initial_mode: Option<PermissionMode>,
        initial_prompt: Option<zhuye_protocol::PromptSelection>,
        initial_goal: Option<(zhuye_protocol::GoalState, bool)>,
    ) -> anyhow::Result<()> {
        rebind::rebind_session_forced_with_restore(
            self,
            agent,
            sid,
            preload,
            initial_mode,
            initial_prompt,
            initial_goal,
        )
    }

    /// 检查给定 `thread` 是否仍归属于该会话当前的前台或后台保活线程。
    pub(crate) fn owns_thread_for_session(&self, sid: ThreadId, thread: &Arc<AgentThread>) -> bool {
        if self.bound_session_id() == Some(sid)
            && self
                .thread
                .lock()
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, thread))
        {
            return true;
        }
        background::contains_thread_for_session(self, sid, thread)
    }

    /// 将当前前台会话退居后台保活并重建基于最新工作区的未绑定占位线程。
    pub(crate) fn unbind_foreground(
        &self,
        agent: &MinimalAgent,
        force_rebuild_placeholder: bool,
    ) -> anyhow::Result<()> {
        unbind::unbind_foreground(self, agent, force_rebuild_placeholder)
    }

    /// 为当前槽内线程启动唯一事件转发任务。
    pub(crate) fn start_forwarder(&self, agent: &MinimalAgent, sid: Option<ThreadId>) {
        background::start_forwarder(self, agent, sid);
    }

    /// 将单条线程事件按当前前台槽归属分流到前台或后台通道。
    pub(crate) fn route_event(
        &self,
        thread: &Arc<AgentThread>,
        sid: Option<ThreadId>,
        event: Event,
    ) {
        background::route_event(self, thread, sid, event);
    }

    /// 查找后台保活表中指定的会话线程句柄（供移动端 Web 实时挂载，不摘除后台表）。
    pub(crate) fn find_background_thread(&self, sid: ThreadId) -> Option<Arc<AgentThread>> {
        background::find_background_thread(self, sid)
    }

    /// 列出后台保活表中全部 `(ThreadId, Arc<AgentThread>)` 快照。
    pub(crate) fn list_background_threads(&self) -> Vec<(ThreadId, Arc<AgentThread>)> {
        background::list_background_threads(self)
    }

    /// 读取指定会话的在途 Turn 内存预览快照。
    pub(crate) fn live_preview_snapshot(
        &self,
        sid: ThreadId,
    ) -> Option<crate::remote_ext::live_preview::InFlightTurnPreview> {
        self.live_previews.lock().get(&sid).cloned()
    }

    /// 归属到指定会话时更新在途预览缓冲（供移动端中途接入立即可见流式状态）。
    pub(crate) fn observe_live_preview(&self, sid: ThreadId, event: &Event) {
        crate::remote_ext::live_preview::observe_preview_event(
            &mut self.live_previews.lock(),
            sid,
            event,
        );
    }

    /// 返回后台表中当前仍在运行的会话 ID 集合。
    pub(crate) fn live_background_session_ids(&self) -> HashSet<ThreadId> {
        background::live_background_session_ids(self)
    }

    /// 判断指定会话（前/后台）在宿主机上是否仍处于未完成的运行状态。
    pub(crate) fn is_session_running(&self, sid: ThreadId) -> bool {
        background::is_session_running(self, sid)
    }

    /// 清理持有旧配置快照的空闲后台暖线程。
    pub(crate) fn prune_idle_background(&self) {
        background::prune_idle_background(self);
    }

    /// 同步运行期调优参数到后台保活线程。
    pub(crate) fn sync_background_runtime_tuning(
        &self,
        token_budget: Option<Option<u64>>,
        cache_warming: Option<zhuye_llm::CacheWarmingSettings>,
        max_iterations: Option<u32>,
    ) {
        background::sync_background_runtime_tuning(
            self,
            token_budget,
            cache_warming,
            max_iterations,
        );
    }

    /// 原地同步热切换后的模型与路由/压缩策略到后台保活线程（不取消在途回合）。
    pub(crate) fn sync_background_model_hot_switch(&self, params: &BackgroundHotSwitchParams<'_>) {
        background::sync_background_model_hot_switch(self, params);
    }

    #[cfg(test)]
    pub(crate) fn demote_to_background_for_test(&self, sid: ThreadId, thread: Arc<AgentThread>) {
        *self.bound_session_id.lock() = None;
        *self.thread.lock() = None;
        background::demote_background(self, sid, thread);
    }

    #[cfg(test)]
    pub(crate) fn bind_foreground_for_test(&self, sid: ThreadId, thread: Arc<AgentThread>) {
        *self.bound_session_id.lock() = Some(sid);
        *self.thread.lock() = Some(thread);
    }
}

impl MinimalAgent {
    /// 返回宿主机后台表中当前仍在运行的会话 ID 集合（供前端校准后台运行态徽标）。
    pub fn live_background_session_ids(&self) -> HashSet<ThreadId> {
        self.inner.sessions.live_background_session_ids()
    }

    /// 判断指定会话当前是否在宿主机前台或后台仍有活跃运行回合。
    pub fn is_session_running(&self, sid: ThreadId) -> bool {
        self.inner.sessions.is_session_running(sid)
    }
}
