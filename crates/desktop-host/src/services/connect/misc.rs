//! Hooks 管理、KMS 本地知识库与 Side-Channel 旁路任务宿主服务。

use std::time::Duration;

pub use crate::domain::kms::{DreamResult, Page, SearchResult, WikiInfo};
use serde::Serialize;
pub use zhuye_protocol::SideChannelInfo;
use zhuye_protocol::{Event, EventMsg, Op, SideChannelEvent};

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
        (
            TurnSettled,
            "回合收尾通知（含工作区变更交付物汇总），用于只读后置观测",
            NOTIFY,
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
                TurnSettled => "turn_settled",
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
        let received = tokio::time::timeout_at(deadline, rx.recv())
            .await
            .map_err(|_| HostError {
                msg: "timed out waiting for side-channel reply".into(),
            })?;
        let ev = match received {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(dropped)) => {
                tracing::warn!(dropped, "side-channel wait event stream lagged");
                continue;
            }
            Err(e) => {
                return Err(HostError {
                    msg: format!("session event stream closed: {e}"),
                });
            }
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_events_are_populated() {
        let events = list_hook_events();
        assert!(events.iter().any(|e| e.kind == "pre_tool_use"));
    }
}
