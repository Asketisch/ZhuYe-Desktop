//! 会话切走时保留插件运行时，避免把仍存活的后台会话当成已关闭。
//!
//! 插件运行时原先只有前台一份：换绑新会话会派发 `SessionEnd` 并卸载旧 runtime。
//! Plan 审批 waiter 挂在该 runtime 上，一切走就被取消，切回后既看不到挂起审批，
//! 也不能再批准。后台线程本身按设计保活，因此仍存活的旧会话只停放入旁表，
//! 切回时再装回前台；真正取消、驱逐或删除时才结束并卸载。

use std::collections::HashMap;
use std::sync::Arc;

use zhuye_core::AgentThread;
use zhuye_plugin::reload_plugins_v2;
use zhuye_protocol::ThreadId;

use super::super::MinimalAgent;
use super::super::plugin_hooks::{PluginHookBridge, PluginHookSlot};
use super::{PluginRuntimeContext, empty_reload_options};

/// 一份已离开前台、但仍随会话线程存活的插件挂载。
pub(crate) struct ParkedPluginMount {
    thread: Arc<AgentThread>,
    runtime: Option<zhuye_plugin::PluginRuntime>,
    context: PluginRuntimeContext,
    bridge: Arc<PluginHookBridge>,
}

impl MinimalAgent {
    /// 前台换绑后，若目标会话的插件挂载被停放，则装回前台。
    ///
    /// 必须在目标线程已经成为当前线程之后调用。等待挂载锁，保证上一会话的
    /// 异步挂载已经把旧 runtime 停放完毕，避免切回时停放表还是空的。
    pub(crate) async fn restore_foreground_plugin_mount(&self) {
        let _guard = self.inner.plugin_mount_lock.lock().await;
        self.discard_cancelled_parked_mounts_locked().await;
        let Some(thread) = self.current_thread() else {
            return;
        };
        let Some(sid) = self.bound_session_id() else {
            return;
        };
        let parked = self.inner.parked_plugin_mounts.lock().remove(&sid);
        let Some(parked) = parked else {
            return;
        };
        if parked.thread.cancel_token().is_cancelled() || !Arc::ptr_eq(&parked.thread, &thread) {
            finish_parked_mount(parked).await;
            return;
        }
        // 当前前台若还挂着别的存活会话，先停放，再装回目标会话。
        self.park_current_mount_locked(Some(&thread)).await;
        self.install_parked_mount_locked(parked).await;
    }

    /// 删除、归档或线程已取消时，结束该会话停放的插件挂载。
    pub(crate) async fn finish_plugin_mount_for_session(&self, sid: ThreadId) {
        let _guard = self.inner.plugin_mount_lock.lock().await;
        if self
            .inner
            .plugin_runtime_context
            .lock()
            .as_ref()
            .is_some_and(|ctx| ctx.session_id == sid)
        {
            self.finish_current_mount_locked().await;
        }
        let parked = self.inner.parked_plugin_mounts.lock().remove(&sid);
        if let Some(parked) = parked {
            finish_parked_mount(parked).await;
        }
    }
}

impl MinimalAgent {
    /// 挂载新会话前处理上一份前台挂载。调用方必须已持有 `plugin_mount_lock`。
    pub(crate) async fn park_or_finish_previous_mount(&self, next: &Arc<AgentThread>) {
        self.discard_cancelled_parked_mounts_locked().await;
        let previous_owner = self
            .inner
            .plugin_runtime_context
            .lock()
            .as_ref()
            .and_then(|ctx| ctx.owner.upgrade());
        let keep_alive = previous_owner
            .as_ref()
            .is_some_and(|owner| !owner.cancel_token().is_cancelled() && !Arc::ptr_eq(owner, next));
        if keep_alive {
            self.park_current_mount_locked(Some(next)).await;
        } else {
            self.finish_current_mount_locked().await;
        }
    }

    async fn park_current_mount_locked(&self, next: Option<&Arc<AgentThread>>) {
        let context = self.inner.plugin_runtime_context.lock().clone();
        let Some(context) = context else {
            return;
        };
        let Some(owner) = context.owner.upgrade() else {
            self.finish_current_mount_locked().await;
            return;
        };
        if owner.cancel_token().is_cancelled()
            || next.is_some_and(|thread| Arc::ptr_eq(&owner, thread))
        {
            self.finish_current_mount_locked().await;
            return;
        }
        let bridge = self
            .inner
            .mounted_plugin_bridge
            .lock()
            .clone()
            .unwrap_or_else(|| context.bridge.clone());
        let runtime = self.inner.plugin_runtime.lock().await.take();
        *self.inner.plugin_runtime_context.lock() = None;
        *self.inner.mounted_plugin_bridge.lock() = None;
        let sid = context.session_id;
        let parked = ParkedPluginMount {
            thread: owner,
            runtime,
            context,
            bridge,
        };
        let previous = self.inner.parked_plugin_mounts.lock().insert(sid, parked);
        if let Some(previous) = previous {
            finish_parked_mount(previous).await;
        }
        tracing::debug!(%sid, "parked plugin runtime for background session");
    }

    async fn finish_current_mount_locked(&self) {
        let previous = self.inner.mounted_plugin_bridge.lock().take();
        *self.inner.plugin_runtime_context.lock() = None;
        if let Some(previous) = previous {
            previous.finish().await;
        }
        let old = Arc::clone(&self.inner.plugin_runtime);
        reload_plugins_v2(&old, empty_reload_options()).await;
    }

    async fn install_parked_mount_locked(&self, parked: ParkedPluginMount) {
        *self.inner.plugin_runtime.lock().await = parked.runtime;
        *self.inner.plugin_runtime_context.lock() = Some(parked.context.clone());
        *self.inner.mounted_plugin_bridge.lock() = Some(parked.bridge.clone());
        let (activate, _activation) = tokio::sync::watch::channel(true);
        *self.inner.plugin_hook_slot.lock() = Some(PluginHookSlot {
            thread: Arc::downgrade(&parked.thread),
            bridge: parked.bridge,
            activate,
        });
        tracing::debug!(
            sid = %parked.context.session_id,
            "restored plugin runtime for foreground session"
        );
    }

    async fn discard_cancelled_parked_mounts_locked(&self) {
        let stale: Vec<ParkedPluginMount> = {
            let mut parked = self.inner.parked_plugin_mounts.lock();
            let dead: Vec<ThreadId> = parked
                .iter()
                .filter(|(_, mount)| mount.thread.cancel_token().is_cancelled())
                .map(|(sid, _)| *sid)
                .collect();
            dead.into_iter()
                .filter_map(|sid| parked.remove(&sid))
                .collect()
        };
        for mount in stale {
            finish_parked_mount(mount).await;
        }
    }
}

async fn finish_parked_mount(mut parked: ParkedPluginMount) {
    parked.bridge.finish().await;
    let shared = zhuye_plugin::empty_plugin_runtime();
    *shared.lock().await = parked.runtime.take();
    reload_plugins_v2(&shared, empty_reload_options()).await;
}

/// 停放表类型别名，供 `MinimalAgentInner` 字段使用。
pub(crate) type ParkedPluginMounts = HashMap<ThreadId, ParkedPluginMount>;
