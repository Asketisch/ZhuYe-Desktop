//! 运行时只读状态服务 —— 凭证池健康度、子代理调用记录、记忆分段与配置位置诊断。

use serde::{Deserialize, Serialize};
use zhuye_protocol::ThreadId;

use super::memory::{MemoryContext, validate_context};
use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 单个模型组的凭证池健康度（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialPoolStatus {
    /// 模型组 id（`[[model_group]]` 的 `id`，同时是 registry 池名）。
    pub group: String,
    /// 组的接入端点（`openai` / `anthropic` / `ollama`）。
    pub endpoint: String,
    /// 池内凭证总数（含组级 `api_key` 的隐式条目）。
    pub total: usize,
    /// 当前未处于冷却的凭证数。
    pub healthy: usize,
    /// 健康凭证的 label 列表。
    pub healthy_labels: Vec<String>,
}

/// 查询各模型组的凭证池健康度。
pub fn credential_pool_status(agent: &MinimalAgent) -> Vec<CredentialPoolStatus> {
    let cfg = agent.inner.cfg.read().clone();
    let registry = agent.inner.model_registry.lock().clone();

    let mut out: Vec<CredentialPoolStatus> = Vec::new();
    for group in &cfg.model_group {
        let id = group.id.trim();
        if id.is_empty() {
            continue;
        }
        let has_key = group
            .api_key
            .as_deref()
            .is_some_and(|key| !key.trim().is_empty());
        let total = usize::from(has_key) + group.credentials.len();
        if total == 0 {
            continue;
        }
        let healthy_labels: Vec<String> = match registry.as_ref() {
            Some(reg) => reg
                .healthy_clients(&format!("{id}/any"))
                .into_iter()
                .map(|c| c.label)
                .collect(),
            None => Vec::new(),
        };
        out.push(CredentialPoolStatus {
            group: id.to_string(),
            endpoint: group.endpoint.trim().to_string(),
            total,
            healthy: healthy_labels.len(),
            healthy_labels,
        });
    }
    out
}

/// 一条已完成的子代理调用（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentCallRecord {
    /// 工具名（`call_<role>`）。
    pub tool_name: String,
    /// 任务摘要。
    pub task_summary: String,
    /// 结果摘要。
    pub result_summary: String,
    /// 触发的迭代序号。
    pub iteration: u32,
    /// 写入时间（RFC3339）。
    pub created_at: String,
}

/// 查询本会话已完成的子代理调用（core 的 `SubagentRegistry` 快照）。
pub fn recovery_state(agent: &MinimalAgent) -> Vec<SubagentCallRecord> {
    let thread = agent.current_thread();
    let Some(thread) = thread else {
        return Vec::new();
    };
    let Some(m4) = thread.config().m4.as_ref() else {
        return Vec::new();
    };
    m4.subagent_registry
        .snapshot()
        .into_iter()
        .map(|e| SubagentCallRecord {
            tool_name: e.tool_name,
            task_summary: e.task_summary,
            result_summary: e.result_summary,
            iteration: e.iteration,
            created_at: e.created_at.to_rfc3339(),
        })
        .collect()
}

/// 记忆的一个分段（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySectionInfo {
    /// scope（`project` / `user`）。
    pub scope: String,
    /// `## ` 标题；无标题条目为空串。
    pub title: String,
    /// 正文。
    pub body: String,
    /// 文件内序号（0-based，保持原顺序）。
    pub index: usize,
    /// 正文 Unicode 字符数。
    pub chars: usize,
}

/// 查询磁盘记忆的分段候选项。
pub async fn memory_sections(
    agent: &MinimalAgent,
    expected_context: Option<&MemoryContext>,
) -> HostResult<Vec<MemorySectionInfo>> {
    let _transition = agent.lock_session_transition().await;
    validate_context(agent, expected_context)?;
    let _memory = agent.inner.memory_write_lock.lock().await;
    let sections = agent
        .inner
        .memory_store
        .sections(&agent.workspace(), &agent.active_agent())
        .map_err(HostError::from)?;
    Ok(sections
        .into_iter()
        .map(|sec| MemorySectionInfo {
            scope: sec.scope.to_string(),
            title: sec.title,
            chars: sec.body.chars().count(),
            body: sec.body,
            index: sec.index,
        })
        .collect())
}

/// 配置文件与分析上报的状态（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigInfo {
    /// 配置文件绝对路径；HOME 缺失时为 null。
    pub path: Option<String>,
    /// 配置文件是否实际存在。
    pub exists: bool,
    /// 分析上报是否启用。
    pub analytics_enabled: bool,
    /// 核心给出的分析状态描述（一行）。
    pub analytics_status: String,
    /// 当前工作区目录。
    pub workspace: String,
    /// 当前活跃 agent 名。
    pub active_agent: String,
    /// 配置健康问题及其严重程度。
    pub issues: Vec<crate::domain::config_health::ConfigHealthIssue>,
}

/// 查询配置位置与分析健康度。
pub fn config_info(agent: &MinimalAgent) -> ConfigInfo {
    let cfg = agent.cfg_snapshot();
    let path = agent.inner.host_workspace.config_file_path();
    ConfigInfo {
        exists: path.as_ref().is_some_and(|p| p.exists()),
        path: path.map(|p| p.display().to_string()),
        analytics_enabled: cfg
            .analytics
            .as_ref()
            .and_then(|a| a.enabled)
            .unwrap_or(false),
        analytics_status: zhuye_config::analytics::status_line(cfg.analytics.as_ref()),
        workspace: agent.workspace().display().to_string(),
        active_agent: agent.active_agent(),
        issues: crate::domain::config_health::config_health_issues(&cfg),
    }
}

/// 查询当前构建启用的 `zhuye-ast` 语言 ID 列表。
pub fn list_ast_languages() -> Vec<String> {
    let grid = zhuye_ast::LanguageGrid::with_defaults();
    grid.list().into_iter().map(str::to_string).collect()
}

/// 供测试与内部辅助使用的 `ThreadId` 构造器。
#[allow(dead_code)]
fn test_thread_id() -> ThreadId {
    ThreadId::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_ast_languages_includes_all_enabled_grammars() {
        let langs = list_ast_languages();
        assert!(
            langs.len() >= 20,
            "lang-all 应启用 >= 20 种树状语法，实际: {langs:?}"
        );
        for expected in ["rust", "typescript", "python", "go", "java", "swift", "php"] {
            assert!(langs.iter().any(|l| l == expected), "缺少 {expected}");
        }
    }
}
