//! 会话策略读取快照与跨 Store/宿主机副作用统一调度器。
//!
//! 严格区分无副作用读投影（`read_submit_policy_snapshot` / `resolve_exit_plan_fallback_mode`）
//! 与原子化副作用入口（`apply_permission_selection` / `exit_plan_mode_effect` / `rewind_and_resubmit`），
//! 消除斜杠命令、Plan Dock 与弹窗各自的半步同步分叉。

use gpui_kit::App;
use zhuye_desktop_host::services;
use zhuye_protocol::{ApprovalPolicy, PermissionMode, PromptSelection, ThreadId, UserInputItem};

use crate::app::HostRuntime;
use crate::stores::agent_store::AgentStoreHandle;
use crate::stores::policy::{
    read_approval_policy, read_permission_preference, read_prompt_selection, write_approval_policy,
    write_permission_preference,
};
use crate::stores::preferences::PreferencesStore;
use crate::stores::types::ToastKind;

/// 回合提交前所需的只读策略快照（零状态修改、零异步副作用）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubmitPolicySnapshot {
    pub approval_policy: ApprovalPolicy,
    pub permission_mode: Option<String>,
    pub prompt_selection: Option<PromptSelection>,
}

/// 从 `PreferencesStore` 只读提取当前会话提交所需的审批策略、工作模式与提示词选择。
pub fn read_submit_policy_snapshot(
    cx: &App,
    session_id: Option<&str>,
    include_mode_and_prompt: bool,
) -> SubmitPolicySnapshot {
    let Some(prefs) = cx.try_global::<PreferencesStore>() else {
        return SubmitPolicySnapshot::default();
    };
    SubmitPolicySnapshot {
        approval_policy: read_approval_policy(prefs, session_id),
        permission_mode: include_mode_and_prompt
            .then(|| read_permission_preference(prefs, session_id))
            .flatten(),
        prompt_selection: include_mode_and_prompt
            .then(|| read_prompt_selection(prefs, session_id))
            .flatten(),
    }
}

/// 解析退出 Plan 模式时应恢复的基础权限模式（尊重该会话先前的 `ApprovalPolicy::Prompt`）。
pub fn resolve_exit_plan_fallback_mode(cx: &App, session_id: Option<&str>) -> &'static str {
    let is_prompt = cx
        .try_global::<PreferencesStore>()
        .is_some_and(|p| read_approval_policy(p, session_id) == ApprovalPolicy::Prompt);
    if is_prompt { "prompt" } else { "auto" }
}

/// 仅更新本地偏好与前端 `AgentStore` 权限模式（不立即触发宿主机 op，供首条提交前的 `/plan <任务>` 使用）。
pub fn sync_local_permission_mode(mode: &str, pending_sync: bool, cx: &mut App) {
    let sid = active_session_id(cx);
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        write_permission_preference(prefs, sid.as_deref(), mode);
    }
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |s, cx| {
            s.set_permission_mode(mode, pending_sync, cx);
        });
    }
}

/// 原子同步权限工作模式（及可选审批策略）：写偏好存储 + 更新 `AgentStore` + 异步通知宿主机。
pub fn apply_permission_selection(
    mode: PermissionMode,
    policy: Option<ApprovalPolicy>,
    pending_sync: bool,
    cx: &mut App,
) {
    let sid = active_session_id(cx);
    if let (Some(p), Some(prefs)) = (policy, cx.try_global::<PreferencesStore>()) {
        write_approval_policy(prefs, sid.as_deref(), p);
    }
    sync_local_permission_mode(mode.as_str(), pending_sync, cx);
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        let target_sid = sid.as_deref().and_then(|s| ThreadId::parse_str(s).ok());
        if let Some(p) = policy {
            host.agent.set_pinned_approval_policy(
                target_sid.or_else(|| host.agent.bound_session_id()),
                p,
            );
        }
        cx.spawn(async move |_| {
            let _ = host
                .spawn_agent(|agent| async move {
                    if let Some(p) = policy {
                        if p == ApprovalPolicy::FullAccess {
                            let _ = services::connect::ensure_full_access_network(&agent).await;
                        }
                        let _ = services::agent::set_approval_policy(&agent, target_sid, p).await;
                    }
                    services::agent::set_permission_mode_typed(&agent, mode).await
                })
                .await;
        })
        .detach();
    }
}

/// 统一退出 Plan 模式（Plan Dock 按钮与 `/exit-plan` 斜杠命令共用，三方状态保持一致）。
pub fn exit_plan_mode_effect(cx: &mut App) {
    let sid = active_session_id(cx);
    let next_mode = resolve_exit_plan_fallback_mode(cx, sid.as_deref());
    sync_local_permission_mode(next_mode, false, cx);
    if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
        cx.spawn(async move |_| {
            let _ = host
                .spawn_agent(|agent| async move { services::agent::exit_plan_mode(&agent).await })
                .await;
        })
        .detach();
    }
}

/// 回退历史回合后重新提交的参数包（编辑重发与重新生成共用）。
pub struct RewindResubmitRequest {
    pub rewind_id: String,
    pub was_running: bool,
    pub preview: String,
    pub items: Vec<UserInputItem>,
    pub workspace: Option<String>,
    pub source_command: Option<String>,
    pub plan_task: bool,
    pub goal_arg: Option<String>,
}

/// 统一「绑会话 -> 中断运行中回合 -> 阻塞 `Op::Rewind` -> 乐观截断 UI 并重新提交」流水线。
pub fn rewind_and_resubmit(req: RewindResubmitRequest, cx: &mut App) {
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return;
    };
    let Some(store_h) = cx.try_global::<AgentStoreHandle>().cloned() else {
        return;
    };
    let target_sid = store_h
        .0
        .read(cx)
        .state()
        .loaded_session_id()
        .map(str::to_owned);
    let agent_for_store = host.agent.clone();

    cx.spawn(async move |cx| {
        let rewind_bg = req.rewind_id.clone();
        let res = host
            .spawn_agent(|agent| async move {
                if let Some(sid_str) = target_sid.as_deref()
                    && let Ok(tid) = ThreadId::parse_str(sid_str)
                    && agent.model_registry_ready()
                    && agent.bound_session_id() != Some(tid)
                {
                    services::sessions::bind_session(&agent, tid).await?;
                }
                if req.was_running {
                    let _ = services::agent::interrupt(&agent, None).await;
                }
                services::agent::rewind(&agent, Some(rewind_bg)).await
            })
            .await;

        match res {
            Ok(Ok(_)) => {
                store_h.0.update(cx, |store, cx| {
                    store.apply_optimistic_rewind(&req.rewind_id);
                    store.submit_configured(
                        req.preview,
                        req.items,
                        req.workspace,
                        req.source_command,
                        req.plan_task,
                        req.goal_arg,
                        agent_for_store,
                        cx,
                    );
                });
            }
            Ok(Err(err)) => {
                tracing::error!(error = %err.msg, "回退历史消息失败");
                store_h.0.update(cx, |store, cx| {
                    store.push_toast(ToastKind::Error, err.msg, cx);
                });
            }
            Err(join_err) => {
                let msg = format!("回退任务异常终止: {join_err}");
                tracing::error!(error = %msg);
                store_h.0.update(cx, |store, cx| {
                    store.push_toast(ToastKind::Error, msg, cx);
                });
            }
        }
    })
    .detach();
}

fn active_session_id(cx: &App) -> Option<String> {
    cx.try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().loaded_session_id().map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::*;
    use crate::stores::AgentStore;

    #[gpui_kit::test]
    fn read_snapshot_is_pure_and_effects_sync_prefs_with_agent_store(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = cx.new(|_| AgentStore::new());
            cx.set_global(AgentStoreHandle(store.clone()));
            cx.set_global(PreferencesStore::load_from(None));

            // 1. 只读快照在无改动时稳定返回默认值
            let snap = read_submit_policy_snapshot(cx, None, true);
            assert_eq!(snap.approval_policy, ApprovalPolicy::Auto);
            assert_eq!(snap.permission_mode, None);

            // 2. apply_permission_selection 同步写 PreferencesStore 与 AgentStore
            apply_permission_selection(
                PermissionMode::Prompt,
                Some(ApprovalPolicy::Prompt),
                true,
                cx,
            );
            let after_mode = read_submit_policy_snapshot(cx, None, true);
            assert_eq!(after_mode.approval_policy, ApprovalPolicy::Prompt);
            assert_eq!(after_mode.permission_mode.as_deref(), Some("prompt"));
            assert_eq!(store.read(cx).state().permission_mode(), "prompt");

            // 3. Plan -> exit_plan_mode_effect 依据该会话先前的 ApprovalPolicy::Prompt 回到 "prompt"
            apply_permission_selection(PermissionMode::Plan, None, false, cx);
            assert_eq!(store.read(cx).state().permission_mode(), "plan");
            exit_plan_mode_effect(cx);
            assert_eq!(store.read(cx).state().permission_mode(), "prompt");
            assert_eq!(
                read_submit_policy_snapshot(cx, None, true)
                    .permission_mode
                    .as_deref(),
                Some("prompt")
            );
        });
    }
}
