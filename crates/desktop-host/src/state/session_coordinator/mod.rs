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

/// 后台会话线程表上限。切走的会话保留后台运行；超限按「空闲优先、最旧兜底」驱逐。
pub const MAX_BACKGROUND_THREADS: usize = 8;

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
    pub(super) session_tx: broadcast::Sender<Event>,
    pub(super) background_tx: broadcast::Sender<(ThreadId, Event)>,
}

impl SessionCoordinator {
    pub(crate) fn new() -> Self {
        let (session_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
        let (background_tx, _) = broadcast::channel(SESSION_BROADCAST_CAPACITY);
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
            session_tx,
            background_tx,
        }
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

    /// 获取前台广播发送方句柄。
    pub(crate) fn session_tx(&self) -> broadcast::Sender<Event> {
        self.session_tx.clone()
    }

    /// 向前台会话通道发送事件（无订阅者时静默忽略）。
    pub(crate) fn emit_session_event(&self, event: Event) {
        let _ = self.session_tx.send(event);
    }

    /// 向后台会话通道发送事件（无订阅者时静默忽略）。
    pub(crate) fn emit_background_event(&self, sid: ThreadId, event: Event) {
        let _ = self.background_tx.send((sid, event));
    }

    /// 当前前台远程会话 id。
    pub(crate) fn foreground_remote(&self) -> Option<String> {
        self.foreground_remote.lock().clone()
    }

    /// 当前前台远程工作区 `(host_name, remote_cwd)`（同步读取供 UI/终端即时响应）。
    pub(crate) fn foreground_remote_workspace(&self) -> Option<(String, String)> {
        if self.foreground_remote.lock().is_none() {
            return None;
        }
        self.foreground_remote_ws.lock().clone()
    }

    /// 同步写入前台远程工作区 `(host_name, remote_cwd)`。
    pub(crate) fn set_foreground_remote_ws(&self, ws: Option<(String, String)>) {
        *self.foreground_remote_ws.lock() = ws;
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

    /// 强制重绑当前会话，同时把旧线程上的显式提示词选择注入新挂载的 `SmartPromptPlugin`。
    pub(crate) fn rebind_forced_with_prompt(
        &self,
        agent: &MinimalAgent,
        sid: ThreadId,
        preload: Vec<ChatMessage>,
        initial_mode: Option<PermissionMode>,
        initial_prompt: Option<zhuye_protocol::PromptSelection>,
    ) -> anyhow::Result<()> {
        rebind::rebind_session_forced_with_prompt(
            self,
            agent,
            sid,
            preload,
            initial_mode,
            initial_prompt,
        )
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

    /// 返回后台表中当前仍在运行的会话 ID 集合。
    pub(crate) fn live_background_session_ids(&self) -> HashSet<ThreadId> {
        background::live_background_session_ids(self)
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
    ) {
        background::sync_background_runtime_tuning(self, token_budget, cache_warming);
    }

    #[cfg(test)]
    pub(crate) fn demote_to_background_for_test(&self, sid: ThreadId, thread: Arc<AgentThread>) {
        *self.bound_session_id.lock() = None;
        *self.thread.lock() = None;
        background::demote_background(self, sid, thread);
    }
}

impl MinimalAgent {
    /// 返回宿主机后台表中当前仍在运行的会话 ID 集合（供前端校准后台运行态徽标）。
    pub fn live_background_session_ids(&self) -> HashSet<ThreadId> {
        self.inner.sessions.live_background_session_ids()
    }
}
