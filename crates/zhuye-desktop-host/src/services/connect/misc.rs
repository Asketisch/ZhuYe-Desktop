//! Hooks 管理、KMS 本地知识库、Side-Channel 旁路任务与 OS 沙箱宿主服务。

use std::time::Duration;

use serde::Serialize;
pub use zhuye_kms::{DreamResult, Page, SearchResult, WikiInfo};
pub use zhuye_protocol::SideChannelInfo;
use zhuye_protocol::{Event, EventMsg, Op, SideChannelEvent};
use zhuye_sandbox::{DEFAULT_PROTECTED_ENTRIES, OsSandbox, OsSandboxStatus, detect_backend};

use crate::error::{HostError, HostResult};
pub use crate::hook_store::HookInfo;
use crate::state::MinimalAgent;

/// Hook 生命周期事件说明条目。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookEventInfo {
    pub kind: String,
    pub description: String,
    pub decisions: Vec<String>,
}

/// 启动 Side-Channel 旁路任务返回摘要。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSideChannelResult {
    pub id: String,
    pub agent_name: String,
    pub prompt: String,
    pub started_at_ms: i64,
}

/// OS 沙箱实时诊断快照（综合配置、env 覆盖与平台后端）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxStatusInfo {
    pub enabled: bool,
    pub active: bool,
    pub backend: String,
    pub config_enabled: bool,
    pub allow_network: bool,
    pub env_override: Option<String>,
    pub status_line: String,
    pub protected_entries: Vec<String>,
}

// ── Hooks ───────────────────────────────────────────────────────────────

/// 列出全部已注册 Hook。
pub fn list_hooks(agent: &MinimalAgent) -> HostResult<Vec<HookInfo>> {
    agent.list_hooks().map_err(HostError::from)
}

/// 切换指定 Hook 启停状态并持久化。
pub fn toggle_hook(agent: &MinimalAgent, name: &str, enabled: bool) -> HostResult<()> {
    agent
        .toggle_hook(name.to_string(), enabled)
        .map_err(HostError::from)
}

/// 列出内核支持的全部 Hook 事件参考表。
pub fn list_hook_events() -> Vec<HookEventInfo> {
    use zhuye_hooks::HookEventKind::*;
    const INTERCEPT: &[&str] = &["allow", "block", "inject_message"];
    const NOTIFY: &[&str] = &["allow"];
    const MODEL_BEFORE: &[&str] = &["allow", "block", "inject_message", "switch_model"];
    const MODEL_EXHAUSTED: &[&str] = &["allow", "switch_model"];
    const MODEL_AFTER: &[&str] = &["allow", "cooldown_credential"];
    let table = [
        (
            PreToolUse,
            "工具执行前拦截，可允许、阻断或改写参数",
            INTERCEPT,
        ),
        (PostToolUse, "工具成功执行后通知或注入上下文", INTERCEPT),
        (PostToolUseFailure, "工具执行失败后审计通知", NOTIFY),
        (Stop, "回合结束准备停机时校验（可要求继续迭代）", INTERCEPT),
        (SessionStart, "会话启动/重建完成后触发", NOTIFY),
        (UserPromptSubmit, "用户提交输入进入队列前拦截", INTERCEPT),
        (PreCompact, "上下文压缩前触发", INTERCEPT),
        (PostCompact, "上下文压缩后触发（仅信息通知）", NOTIFY),
        (SessionEnd, "会话结束通知", NOTIFY),
        (TaskCreated, "任务创建后触发（仅通知）", NOTIFY),
        (TaskCompleted, "任务标记完成后触发", NOTIFY),
        (TaskUpdated, "任务其他字段变更后触发", NOTIFY),
        (
            BeforeModelCall,
            "模型调用发起前触发，可切换模型或 effort 路由、注入提示或拒绝",
            MODEL_BEFORE,
        ),
        (
            OnModelPoolExhausted,
            "当前模型凭据池全部耗尽/冷却时触发，可返回跨模型降级切换",
            MODEL_EXHAUSTED,
        ),
        (
            AfterModelCall,
            "模型单次流式调用成功后触发，用于配额记账或主动冷却凭据",
            MODEL_AFTER,
        ),
    ];
    table
        .into_iter()
        .map(|(kind, description, decisions)| {
            let k = match kind {
                PreToolUse => "pre_tool_use",
                PostToolUse => "post_tool_use",
                PostToolUseFailure => "post_tool_use_failure",
                Stop => "stop",
                SessionStart => "session_start",
                UserPromptSubmit => "user_prompt_submit",
                PreCompact => "pre_compact",
                PostCompact => "post_compact",
                SessionEnd => "session_end",
                TaskCreated => "task_created",
                TaskCompleted => "task_completed",
                TaskUpdated => "task_updated",
                BeforeModelCall => "before_model_call",
                OnModelPoolExhausted => "on_model_pool_exhausted",
                AfterModelCall => "after_model_call",
            };
            HookEventInfo {
                kind: k.to_string(),
                description: description.to_string(),
                decisions: decisions.iter().map(|d| d.to_string()).collect(),
            }
        })
        .collect()
}

// ── KMS ─────────────────────────────────────────────────────────────────

/// 列出全部本地知识库。
pub fn list_wikis(agent: &MinimalAgent) -> HostResult<Vec<WikiInfo>> {
    Ok(agent.kms_manager().list_wikis()?)
}

/// 创建知识库。
pub fn create_wiki(
    agent: &MinimalAgent,
    name: &str,
    description: Option<String>,
) -> HostResult<WikiInfo> {
    Ok(agent.kms_manager().create_wiki(name, description)?)
}

/// 删除知识库。
pub fn delete_wiki(agent: &MinimalAgent, name: &str) -> HostResult<()> {
    Ok(agent.kms_manager().delete_wiki(name)?)
}

/// 保存知识库页面（Markdown）。
pub fn save_page(
    agent: &MinimalAgent,
    wiki: &str,
    page: &str,
    content: &str,
    title: Option<String>,
    tags: Vec<String>,
) -> HostResult<Page> {
    save_page_with_options(agent, wiki, page, content, title, tags, false, None)
}

/// 保存知识库页面（支持 CAS 并发乐观锁与仅创建约束）。
#[allow(clippy::too_many_arguments)]
pub fn save_page_with_options(
    agent: &MinimalAgent,
    wiki: &str,
    page: &str,
    content: &str,
    title: Option<String>,
    tags: Vec<String>,
    create_only: bool,
    expected_content: Option<String>,
) -> HostResult<Page> {
    if create_only && expected_content.is_some() {
        return Err(HostError {
            msg: "createOnly and expectedContent cannot be combined".into(),
        });
    }
    let manager = agent.kms_manager();
    if create_only {
        Ok(manager.create_page(wiki, page, content, title, tags)?)
    } else if let Some(expected) = expected_content {
        Ok(manager.save_page_if_unchanged(wiki, page, content, title, tags, &expected)?)
    } else {
        Ok(manager.save_page(wiki, page, content, title, tags)?)
    }
}

/// 读取知识库页面。
pub fn get_page(agent: &MinimalAgent, wiki: &str, page: &str) -> HostResult<Page> {
    Ok(agent.kms_manager().get_page(wiki, page)?)
}

/// 列出指定知识库下全部页面。
pub fn list_pages(agent: &MinimalAgent, wiki: &str) -> HostResult<Vec<Page>> {
    Ok(agent.kms_manager().list_pages(wiki)?)
}

/// 全文检索本地知识库。
pub fn kms_search(agent: &MinimalAgent, query: &str) -> HostResult<Vec<SearchResult>> {
    Ok(agent.kms_manager().search(query)?)
}

/// 将 `/dream` 提取的会话洞察固化入知识库。
pub fn kms_dream(
    agent: &MinimalAgent,
    insights: Vec<String>,
    sessions_analyzed: usize,
) -> HostResult<DreamResult> {
    Ok(agent.kms_manager().dream(insights, sessions_analyzed)?)
}

// ── Side-Channel ────────────────────────────────────────────────────────

async fn submit_side_channel_wait(agent: &MinimalAgent, op: Op) -> HostResult<Event> {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let mut rx = agent.subscribe_session();
    let sub_id = agent.submit_op(op).await?;
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        let ev = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .map_err(|_| HostError {
                msg: "timed out waiting for side-channel reply".into(),
            })?
            .map_err(|e| HostError {
                msg: format!("session event stream closed: {e}"),
            })?;
        if ev.id == sub_id {
            return Ok(ev);
        }
    }
}

/// 启动一条引擎原生旁路 agent 任务并等待启动确认。
pub async fn start_side_channel(
    agent: &MinimalAgent,
    agent_name: String,
    prompt: String,
) -> HostResult<StartSideChannelResult> {
    if prompt.trim().is_empty() {
        return Err(HostError {
            msg: "side-channel prompt cannot be empty".into(),
        });
    }
    let event = submit_side_channel_wait(
        agent,
        Op::StartSideChannel {
            agent: agent_name,
            prompt,
        },
    )
    .await?;
    match event.msg {
        EventMsg::SideChannelStarted(SideChannelEvent::Started {
            id,
            agent_name,
            prompt,
            started_at_ms,
        }) => Ok(StartSideChannelResult {
            id,
            agent_name,
            prompt,
            started_at_ms,
        }),
        EventMsg::SideChannelFinished(SideChannelEvent::Error { message, .. }) => Err(HostError {
            msg: format!("side-channel failed to start: {message}"),
        }),
        other => Err(HostError {
            msg: format!("unexpected side-channel reply: {other:?}"),
        }),
    }
}

/// 取消指定 id 的运行中 Side-Channel（未知或已终态返回 `false`）。
pub async fn cancel_side_channel(agent: &MinimalAgent, id: &str) -> HostResult<bool> {
    let running = list_side_channels(agent)
        .await?
        .into_iter()
        .any(|c| c.id == id && c.status == "running");
    if !running {
        return Ok(false);
    }
    agent
        .submit_op(Op::CancelSideChannel { id: id.to_string() })
        .await?;
    Ok(true)
}

/// 查询当前全部 Side-Channel 快照。
pub async fn list_side_channels(agent: &MinimalAgent) -> HostResult<Vec<SideChannelInfo>> {
    let event = submit_side_channel_wait(agent, Op::QuerySideChannels { id: None }).await?;
    match event.msg {
        EventMsg::SideChannelStatus(snapshot) => Ok(snapshot.channels),
        other => Err(HostError {
            msg: format!("unexpected side-channel reply: {other:?}"),
        }),
    }
}

/// 获取单条 Side-Channel 快照。
pub async fn get_side_channel(agent: &MinimalAgent, id: &str) -> HostResult<SideChannelInfo> {
    let event = submit_side_channel_wait(
        agent,
        Op::QuerySideChannels {
            id: Some(id.to_string()),
        },
    )
    .await?;
    let channels = match event.msg {
        EventMsg::SideChannelStatus(snapshot) => snapshot.channels,
        other => {
            return Err(HostError {
                msg: format!("unexpected side-channel reply: {other:?}"),
            });
        }
    };
    channels
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| HostError {
            msg: format!("side-channel '{id}' not found"),
        })
}

// ── OS Sandbox ──────────────────────────────────────────────────────────

/// 获取当前真实 OS 沙箱开关、网络权限、平台后端与受保护路径策略摘要。
pub fn sandbox_status(agent: &MinimalAgent) -> SandboxStatusInfo {
    let (config_enabled, writable_dirs, allow_network) = {
        let cfg = agent.cfg();
        let guard = cfg.read();
        (
            crate::domain::sandbox::normalize_os_level(guard.sandbox.os_level),
            guard.sandbox.writable_dirs.clone(),
            guard.sandbox.allow_network,
        )
    };
    let env_override = crate::state::sandbox::env_override();
    let effective = crate::state::sandbox::effective_os_sandbox_enabled(config_enabled);
    let sandbox = OsSandbox::resolve(Some(config_enabled), writable_dirs, allow_network);
    let status = sandbox.status();
    let backend = match detect_backend() {
        OsSandboxStatus::Seatbelt => "seatbelt",
        OsSandboxStatus::Landlock => "landlock",
        OsSandboxStatus::WindowsJobObject => "windows_job_object",
        OsSandboxStatus::Disabled => "disabled",
        OsSandboxStatus::NoBackend => "none",
    };
    SandboxStatusInfo {
        enabled: effective,
        active: !matches!(
            status,
            OsSandboxStatus::Disabled | OsSandboxStatus::NoBackend
        ),
        backend: backend.to_string(),
        config_enabled,
        allow_network,
        env_override,
        status_line: sandbox.status_line(),
        protected_entries: DEFAULT_PROTECTED_ENTRIES
            .iter()
            .map(|s| s.to_string())
            .collect(),
    }
}

fn should_persist_sandbox_to_disk() -> bool {
    !cfg!(test) || std::env::var_os("ZHUYE_HOME").is_some()
}

fn save_sandbox_cfg(
    agent: &MinimalAgent,
    new_cfg: zhuye_config::ZhuyeConfig,
) -> HostResult<zhuye_config::ZhuyeConfig> {
    if should_persist_sandbox_to_disk() {
        return crate::services::config::persist_config(agent, new_cfg);
    }
    let cfg_arc = agent.cfg();
    let mut guard = cfg_arc.write();
    Ok(std::mem::replace(&mut *guard, new_cfg))
}

/// 修改 `[sandbox].os_level` 配置并立即原子落盘、更新内存配置，返回最新状态。
pub async fn set_sandbox_enabled(
    agent: &MinimalAgent,
    enabled: bool,
) -> HostResult<SandboxStatusInfo> {
    let _guard = agent.inner.config_write_lock.lock().await;
    let mut cfg = agent.cfg().read().clone();
    cfg.sandbox.os_level = Some(enabled);
    let _ = save_sandbox_cfg(agent, cfg)?;
    Ok(sandbox_status(agent))
}

/// 修改 `[sandbox].allow_network` 配置并立即热重绑当前绑定会话线程，使出站网络权限即时生效。
pub async fn set_sandbox_network(
    agent: &MinimalAgent,
    allow: bool,
) -> HostResult<SandboxStatusInfo> {
    let _guard = agent.inner.config_write_lock.lock().await;
    let mut cfg = agent.cfg().read().clone();
    if cfg.sandbox.allow_network == allow {
        return Ok(sandbox_status(agent));
    }
    cfg.sandbox.allow_network = allow;
    let old_cfg = save_sandbox_cfg(agent, cfg.clone())?;
    if old_cfg.sandbox.allow_network != cfg.sandbox.allow_network
        && let Some(err) =
            crate::state::reload::hot_reload_provider_stack(agent, &old_cfg, &cfg).await
    {
        tracing::warn!("[zhuye-gui] sandbox network hot-reload failed: {err}");
    }
    Ok(sandbox_status(agent))
}

/// 在启用或以「完全访问（FullAccess）」提交时，若 `[sandbox].allow_network` 仍为关闭则自动放行并热重绑线程。
pub async fn ensure_full_access_network(agent: &MinimalAgent) -> HostResult<bool> {
    if agent.cfg().read().sandbox.allow_network {
        return Ok(false);
    }
    set_sandbox_network(agent, true).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_events_and_sandbox_status_are_populated() {
        let events = list_hook_events();
        assert!(events.iter().any(|e| e.kind == "pre_tool_use"));
        let agent = MinimalAgent::new_empty_isolated();
        let sb = sandbox_status(&agent);
        assert!(!sb.status_line.is_empty());
        assert!(!sb.allow_network);
        assert!(sb.protected_entries.iter().any(|p| p == ".git"));
    }

    #[tokio::test]
    async fn ensure_full_access_network_rebinds_bound_thread_and_updates_status() {
        let agent = MinimalAgent::new_empty_isolated();
        agent.install_agent_thread().await;
        let sid = zhuye_protocol::ThreadId::new();
        crate::state::rebind::rebind_session(&agent, sid, vec![], None).unwrap();

        let thread_before = agent.inner.thread.lock().clone().unwrap();
        assert_eq!(thread_before.config().sandbox_network, Some(false));
        assert!(!sandbox_status(&agent).allow_network);

        let changed = ensure_full_access_network(&agent).await.unwrap();
        assert!(changed);
        let thread_after = agent.inner.thread.lock().clone().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&thread_before, &thread_after));
        assert_eq!(thread_after.config().sandbox_network, Some(true));
        let st_after = sandbox_status(&agent);
        assert!(st_after.allow_network);
        if cfg!(target_os = "macos") && st_after.active {
            assert!(
                st_after.status_line.contains("网络:允许"),
                "放行出站网络后诊断行应更新: {}",
                st_after.status_line
            );
        }
        assert!(!ensure_full_access_network(&agent).await.unwrap());

        let restricted = set_sandbox_network(&agent, false).await.unwrap();
        assert!(!restricted.allow_network);
        let thread_restricted = agent.inner.thread.lock().clone().unwrap();
        assert_eq!(thread_restricted.config().sandbox_network, Some(false));
    }
}
