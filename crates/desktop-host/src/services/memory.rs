//! 记忆（Memory）增删查与上下文一致性校验服务。

use serde::Deserialize;

use crate::error::{HostError, HostResult};
pub use crate::memory_store::MemoryEntry;
use crate::state::MinimalAgent;
pub use zhuye_memory::storage::editor::MemoryEntryStats;

/// 前端传入的期望上下文，用于防止切换工作区/agent 过程中的过期写入。
#[derive(Debug, Clone, Deserialize)]
pub struct MemoryContext {
    pub workspace: String,
    pub agent: String,
}

/// 校验当前工作区与活跃 agent 是否仍与期望上下文一致。
pub fn validate_context(agent: &MinimalAgent, expected: Option<&MemoryContext>) -> HostResult<()> {
    if let Some(expected) = expected
        && (!crate::workspace::same_path(
            std::path::Path::new(&expected.workspace),
            &agent.workspace(),
        ) || expected.agent != agent.active_agent())
    {
        return Err(HostError {
            msg: "memory workspace or active agent changed; reload and retry".into(),
        });
    }
    Ok(())
}

/// 列出当前工作区与用户作用域的全部记忆条目。
pub async fn list_memory(
    agent: &MinimalAgent,
    expected_context: Option<&MemoryContext>,
) -> HostResult<Vec<MemoryEntry>> {
    let _transition = agent.lock_session_transition().await;
    validate_context(agent, expected_context)?;
    let _memory = agent.inner.memory_write_lock.lock().await;
    let a = agent.clone();
    // 修复原因/依据：记忆列表涉及同步文件读取，放入 spawn_blocking 避免阻塞 Tokio 异步调度线程。
    tokio::task::spawn_blocking(move || a.list_memory())
        .await
        .map_err(|e| HostError {
            msg: format!("list_memory task failed: {e}"),
        })?
        .map_err(HostError::from)
}

/// 新增或更新记忆条目时的可选控制参数。
#[derive(Debug, Default, Clone)]
pub struct AddMemoryOptions<'a> {
    pub replace_document: bool,
    pub create_only: bool,
    pub expected_context: Option<&'a MemoryContext>,
    pub expected_value: Option<String>,
}

/// 新增或更新记忆条目。
pub async fn add_memory(
    agent: &MinimalAgent,
    scope: String,
    key: String,
    value: String,
    opts: AddMemoryOptions<'_>,
) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
    validate_context(agent, opts.expected_context)?;
    let _memory = agent.inner.memory_write_lock.lock().await;
    let a = agent.clone();
    let replace_document = opts.replace_document;
    let create_only = opts.create_only;
    let expected_value = opts.expected_value;
    tokio::task::spawn_blocking(move || {
        a.add_memory(
            scope,
            key,
            value,
            replace_document,
            create_only,
            expected_value,
        )
    })
    .await
    .map_err(|e| HostError {
        msg: format!("add_memory task failed: {e}"),
    })?
    .map_err(HostError::from)
}

/// 移除或编辑记忆条目。
pub async fn remove_memory(
    agent: &MinimalAgent,
    scope: String,
    key: String,
    replace_document: bool,
    expected_context: Option<&MemoryContext>,
    expected_value: Option<String>,
) -> HostResult<()> {
    let _transition = agent.lock_session_transition().await;
    validate_context(agent, expected_context)?;
    let _memory = agent.inner.memory_write_lock.lock().await;
    let a = agent.clone();
    tokio::task::spawn_blocking(move || {
        a.remove_memory(scope, key, replace_document, expected_value)
    })
    .await
    .map_err(|e| HostError {
        msg: format!("remove_memory task failed: {e}"),
    })?
    .map_err(HostError::from)
}

/// 列出当前工作区与用户作用域全部记忆条目的溯源（`source_session`/`source_turn`）与检索命中统计。
pub fn list_memory_stats(agent: &MinimalAgent) -> HostResult<Vec<MemoryEntryStats>> {
    let user_data_dir = zhuye_config::paths::data_path_or_relative(&[]);
    let stack = zhuye_memory::bootstrap_stack(&agent.workspace(), &user_data_dir);
    let editor = stack.editor();
    let agent_name = agent.active_agent();
    let mut out = Vec::new();
    for scope in [
        zhuye_memory::MemoryScope::Project,
        zhuye_memory::MemoryScope::User,
    ] {
        if let Ok(stats) = editor.entry_stats(scope, &agent_name) {
            out.extend(stats);
        }
    }
    Ok(out)
}
