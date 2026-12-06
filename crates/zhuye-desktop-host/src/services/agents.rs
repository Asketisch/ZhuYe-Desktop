//! Agent 定义、活跃 Agent 切换与子代理（Subagent）规格管理服务。
//!
//! UI 无关宿主服务：
//! - `~/.zhuye/agents/*.md` 与插件 agent 定义的合并列表、读写、删除与 frontmatter 校验；
//! - 活跃 agent 状态读取与强制会话重绑切换（含失败回滚）；
//! - 子代理规格列表（TOML > workspace `.zhuye/subagents/` > home > 内置 explorer）。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub use zhuye_agent_def::AgentDefinition;
use zhuye_agent_def::{load_agents_dir, parse_agent_str};
use zhuye_config::SubagentSpecConfig;
use zhuye_memory::MemoryScope;

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 某作用域下的记忆文件路径。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryScopePath {
    /// scope 名（`project` / `user`）。
    pub scope: String,
    /// `MEMORY.md` 的绝对路径。
    pub path: String,
}

/// 当前活跃 agent 的运行时投影信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAgentInfo {
    /// 活跃 agent 名。
    pub name: String,
    /// 是否命中真实的 agent 定义文件（`false` 表示使用内置默认定义）。
    pub def_found: bool,
    /// 该定义显式声明的 memory 作用域。
    pub memory_scopes: Vec<String>,
    /// 单次系统提示注入的记忆字符预算。
    pub inject_budget_chars: usize,
    /// 各作用域记忆文件路径（未声明作用域也会列出方便定位）。
    pub memory_paths: Vec<MemoryScopePath>,
}

/// 子代理规格来源分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentSpecSource {
    /// 全部配置源均为空时的内置兜底 explorer。
    Builtin,
    /// 用户主目录 `~/.zhuye/subagents/<role>.md`。
    UserMarkdown,
    /// 工作区 `<workspace>/.zhuye/subagents/<role>.md`。
    ProjectMarkdown,
    /// `config.toml` 的 `[[subagents]]` 段。
    Config,
}

/// 单条子代理规格的只读投影。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentSpecInfo {
    pub role: String,
    pub name: String,
    pub model: Option<String>,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
    pub allowed_skills: Vec<String>,
    pub max_turns: Option<u32>,
    pub source: SubagentSpecSource,
    pub path: Option<String>,
}

fn agents_dir() -> HostResult<PathBuf> {
    zhuye_config::paths::data_path(&["agents"]).ok_or_else(|| HostError {
        msg: "no HOME dir for agents".into(),
    })
}

/// 校验并返回工作区/用户目录内安全的 `.md` 名称路径（禁止路径穿越）。
fn safe_md_name(raw: &str, kind: &str) -> HostResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(HostError {
            msg: format!("{kind} name cannot be empty"),
        });
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed == ".."
        || trimmed.starts_with("../")
        || trimmed.starts_with("..\\")
        || trimmed.contains('\0')
    {
        return Err(HostError {
            msg: format!("{kind} name contains invalid characters: {raw:?}"),
        });
    }
    Ok(trimmed.to_string())
}

fn agent_path_for(name: &str, dir: &Path) -> HostResult<PathBuf> {
    let valid = safe_md_name(name, "agent")?;
    Ok(dir.join(format!("{valid}.md")))
}

/// 将 `AgentDefinition` 序列化为 `zhuye_agent_def::parse_agent_str` 可往返解析的 YAML frontmatter 文档。
///
/// 通过标准 JSON 标量/列表语法生成 YAML frontmatter 字段（JSON 为 YAML 1.2 子集），
/// 无需额外 `serde_yaml` 写入依赖即可与上游 `parse_agent_str` 严格双向一致。
pub fn serialize_agent_md(def: &AgentDefinition) -> HostResult<String> {
    let mut lines = Vec::new();
    lines.push(format!(
        "name: {}",
        serde_json::to_string(&def.name).map_err(|e| HostError::from(e.to_string()))?
    ));
    lines.push(format!(
        "description: {}",
        serde_json::to_string(&def.description).map_err(|e| HostError::from(e.to_string()))?
    ));
    if def.spawnable {
        lines.push("spawnable: true".to_string());
    }
    if def.readonly {
        lines.push("readonly: true".to_string());
    }
    if !def.tools.is_empty() {
        lines.push(format!(
            "tools: {}",
            serde_json::to_string(&def.tools).map_err(|e| HostError::from(e.to_string()))?
        ));
    }
    if !def.disallowed_tools.is_empty() {
        lines.push(format!(
            "disallowed_tools: {}",
            serde_json::to_string(&def.disallowed_tools)
                .map_err(|e| HostError::from(e.to_string()))?
        ));
    }
    if let Some(model) = &def.model {
        lines.push(format!(
            "model: {}",
            serde_json::to_string(model).map_err(|e| HostError::from(e.to_string()))?
        ));
    }
    if let Some(max_turns) = def.max_turns {
        lines.push(format!("max_turns: {max_turns}"));
    }
    if !def.memory.is_empty() {
        lines.push(format!(
            "memory: {}",
            serde_json::to_string(&def.memory).map_err(|e| HostError::from(e.to_string()))?
        ));
    }
    if !def.mcp_collections.is_empty() {
        lines.push(format!(
            "mcp_collections: {}",
            serde_json::to_string(&def.mcp_collections)
                .map_err(|e| HostError::from(e.to_string()))?
        ));
    }
    Ok(format!(
        "---\n{}\n---\n{}\n",
        lines.join("\n"),
        def.system_prompt
    ))
}

/// 列出所有 agent 定义（用户 `~/.zhuye/agents/` + 已启用插件的 agent 声明，按名称排序）。
pub async fn list_agent_defs(agent: &MinimalAgent) -> HostResult<Vec<AgentDefinition>> {
    let dir = agents_dir()?;
    let map: HashMap<String, AgentDefinition> = load_agents_dir(&dir)?;
    let mut out: Vec<AgentDefinition> = map.into_values().collect();
    for (_plugin_id, caps) in super::plugins::plugin_capabilities(agent).await {
        for item in &caps.agents {
            if out.iter().any(|existing| existing.name == item.name) {
                continue;
            }
            let mut def = std::fs::read_to_string(&item.file_path)
                .ok()
                .and_then(|raw| parse_agent_str(&raw).ok())
                .unwrap_or_else(|| AgentDefinition {
                    name: item.name.clone(),
                    description: item.description.clone().unwrap_or_default(),
                    ..Default::default()
                });
            if def.name.is_empty() {
                def.name = item.name.clone();
            }
            if def.description.is_empty() {
                def.description = item.description.clone().unwrap_or_default();
            }
            out.push(def);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// 按名称读取单条 `~/.zhuye/agents/<name>.md`。
pub fn get_agent_def(name: &str) -> HostResult<AgentDefinition> {
    let dir = agents_dir()?;
    let path = agent_path_for(name, &dir)?;
    let raw = std::fs::read_to_string(&path).map_err(|e| HostError {
        msg: format!("agent def '{name}' not found: {e}"),
    })?;
    parse_agent_str(&raw).map_err(HostError::from)
}

/// 创建或更新一条 agent 定义（写前解析校验，原子落盘）。
pub fn save_agent_def(def: AgentDefinition, create_only: bool) -> HostResult<AgentDefinition> {
    if def.name.trim().is_empty() {
        return Err(HostError {
            msg: "agent def name is required".into(),
        });
    }
    if def.description.trim().is_empty() {
        return Err(HostError {
            msg: "agent def description is required".into(),
        });
    }
    let dir = agents_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = agent_path_for(&def.name, &dir)?;
    let md = serialize_agent_md(&def)?;
    let parsed = parse_agent_str(&md)?;
    if create_only && path.exists() {
        return Err(HostError {
            msg: format!("agent definition already exists: {}", def.name),
        });
    }
    crate::persistence::write_atomic(&path, md.as_bytes())?;
    Ok(parsed)
}

/// 删除 `~/.zhuye/agents/<name>.md`，不存在返回 `false`。
pub fn delete_agent_def(name: &str) -> HostResult<bool> {
    let dir = agents_dir()?;
    let path = agent_path_for(name, &dir)?;
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(&path)?;
    Ok(true)
}

/// 解析/校验 agent markdown 原文（无副作用）。
pub fn parse_agent_md(text: &str) -> HostResult<AgentDefinition> {
    parse_agent_str(text).map_err(HostError::from)
}

fn resolve_active_def(name: &str, workspace: &Path) -> (bool, Vec<String>) {
    let mut agents = load_agents_dir(&zhuye_config::paths::project_data_path(
        workspace,
        &["agents"],
    ))
    .unwrap_or_default();
    agents.extend(
        load_agents_dir(&zhuye_config::paths::data_path_or_relative(&["agents"]))
            .unwrap_or_default(),
    );
    match agents.remove(name) {
        Some(def) => (true, def.memory.iter().map(|s| s.to_string()).collect()),
        None => (false, Vec::new()),
    }
}

/// 查询当前活跃 agent 状态及其记忆注入路径。
pub fn active_agent_info(agent: &MinimalAgent) -> ActiveAgentInfo {
    let name = crate::agent_state::AgentState::active_agent();
    let workspace = agent.workspace();
    let (def_found, memory_scopes) = resolve_active_def(&name, &workspace);
    let home = dirs::home_dir().unwrap_or_default();
    let memory_paths = [MemoryScope::Project, MemoryScope::User]
        .iter()
        .filter_map(|scope| {
            zhuye_memory::resolve_path(*scope, &workspace, &home, &name)
                .ok()
                .map(|p| MemoryScopePath {
                    scope: scope.to_string(),
                    path: p.display().to_string(),
                })
        })
        .collect();
    ActiveAgentInfo {
        name,
        def_found,
        memory_scopes,
        inject_budget_chars: zhuye_memory::MAX_MEMORY_INJECT_CHARS,
        memory_paths,
    }
}

/// 切换活跃 agent 并强制重绑当前会话（失败时自动回滚至原活跃 agent）。
pub async fn set_active_agent(agent: &MinimalAgent, name: &str) -> HostResult<ActiveAgentInfo> {
    let _config_write = agent.inner.config_write_lock.lock().await;
    let _transition = agent.inner.session_transition_lock.lock().await;
    let bound = if let Some(sid) = agent.bound_session_id() {
        let current_mode = agent
            .inner
            .thread
            .lock()
            .as_ref()
            .map(|t| t.config().permission_mode());
        let preload = crate::session_replay::replay_for_preload(&sid)
            .await
            .map_err(|e| HostError {
                msg: format!("replay for active agent failed: {e:#}"),
            })?;
        Some((sid, current_mode, preload))
    } else {
        None
    };
    let previous = crate::agent_state::AgentState::active_agent();
    crate::agent_state::AgentState::set_active_agent(name).map_err(|e| HostError {
        msg: format!("set active agent failed: {e:#}"),
    })?;
    if let Some((sid, current_mode, preload)) = bound
        && let Err(error) =
            crate::state::rebind::rebind_session_forced(agent, sid, preload, current_mode)
    {
        let rollback = crate::agent_state::AgentState::set_active_agent(&previous);
        return Err(HostError {
            msg: match rollback {
                Ok(()) => format!("rebind for active agent failed: {error:#}"),
                Err(rollback_error) => format!(
                    "rebind for active agent failed: {error:#}; restoring previous agent failed: {rollback_error:#}"
                ),
            },
        });
    }
    Ok(active_agent_info(agent))
}

fn load_subagent_dir(dir: &Path, source: SubagentSpecSource) -> Vec<(String, SubagentSpecInfo)> {
    let Ok(specs) = zhuye_subagent::load_subagents_dir(dir) else {
        return Vec::new();
    };
    specs
        .into_iter()
        .map(|s: SubagentSpecConfig| {
            let path = dir.join(format!("{}.md", s.role));
            (
                s.role.clone(),
                SubagentSpecInfo {
                    role: s.role,
                    name: s.name,
                    model: s.model,
                    system_prompt: s.system_prompt,
                    allowed_tools: s.allowed_tools,
                    allowed_skills: s.allowed_skills,
                    max_turns: s.max_turns,
                    source,
                    path: Some(path.display().to_string()),
                },
            )
        })
        .collect()
}

/// 列出全部子代理规格（合并优先级：`config.toml` > 工作区 `.zhuye/subagents/` > 用户目录 > 内置 explorer）。
pub fn list_subagent_specs(agent: &MinimalAgent) -> Vec<SubagentSpecInfo> {
    let mut merged: BTreeMap<String, SubagentSpecInfo> = BTreeMap::new();
    let home_dir = zhuye_config::paths::data_path_or_relative(&["subagents"]);
    for (role, info) in load_subagent_dir(&home_dir, SubagentSpecSource::UserMarkdown) {
        merged.insert(role, info);
    }
    let ws_dir = zhuye_config::paths::project_data_path(&agent.workspace(), &["subagents"]);
    for (role, info) in load_subagent_dir(&ws_dir, SubagentSpecSource::ProjectMarkdown) {
        merged.insert(role, info);
    }
    let cfg_lock = agent.cfg();
    let cfg = cfg_lock.read();
    for spec in &cfg.subagents {
        merged.insert(
            spec.role.clone(),
            SubagentSpecInfo {
                role: spec.role.clone(),
                name: spec.name.clone(),
                model: spec.model.clone(),
                system_prompt: spec.system_prompt.clone(),
                allowed_tools: spec.allowed_tools.clone(),
                allowed_skills: spec.allowed_skills.clone(),
                max_turns: spec.max_turns,
                source: SubagentSpecSource::Config,
                path: None,
            },
        );
    }
    if merged.is_empty() {
        // 内置 explorer 的运行时 spec `system_prompt` 留空,由工厂在 spawn 时按
        // 子代理实际模型解析提示词库 `subagent.explorer`;这里展示的是默认层文案。
        merged.insert(
            "explorer".to_string(),
            SubagentSpecInfo {
                role: "explorer".into(),
                name: "Explorer".into(),
                model: None,
                system_prompt:
                    "You are an explorer subagent. Inspect the codebase and return a concise summary."
                        .into(),
                allowed_tools: vec!["bash".into(), "read".into(), "grep".into(), "glob".into()],
                allowed_skills: vec![],
                max_turns: None,
                source: SubagentSpecSource::Builtin,
                path: None,
            },
        );
    }
    merged.into_values().collect()
}

/// 读取工作区子代理 markdown 原文（`<workspace>/.zhuye/subagents/<role>.md`）。
pub fn get_subagent_spec(agent: &MinimalAgent, role: &str) -> HostResult<Option<String>> {
    let valid = safe_md_name(role, "subagent role")?;
    let path = zhuye_config::paths::project_data_path(&agent.workspace(), &["subagents"])
        .join(format!("{valid}.md"));
    Ok(std::fs::read_to_string(path).ok())
}

/// 校验并原子保存工作区子代理规格 markdown。
pub fn save_subagent_spec(agent: &MinimalAgent, role: &str, markdown: &str) -> HostResult<()> {
    let valid = safe_md_name(role, "subagent role")?;
    zhuye_subagent::parse_subagent_str(markdown).map_err(|e| HostError {
        msg: format!("invalid subagent spec: {e}"),
    })?;
    let dir = zhuye_config::paths::project_data_path(&agent.workspace(), &["subagents"]);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{valid}.md"));
    crate::persistence::write_atomic(&path, markdown.as_bytes())?;
    Ok(())
}

/// 删除工作区子代理规格 markdown 文件。
pub fn delete_subagent_spec(agent: &MinimalAgent, role: &str) -> HostResult<()> {
    let valid = safe_md_name(role, "subagent role")?;
    let path = zhuye_config::paths::project_data_path(&agent.workspace(), &["subagents"])
        .join(format!("{valid}.md"));
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_and_parse_agent_definition_round_trip() {
        let def = AgentDefinition {
            name: "architect".into(),
            description: "设计系统方案".into(),
            spawnable: true,
            readonly: true,
            tools: vec!["read".into(), "grep".into()],
            disallowed_tools: vec!["bash".into()],
            model: Some("anthropic/claude".into()),
            max_turns: Some(12),
            memory: vec![MemoryScope::Project],
            mcp_collections: vec![],
            system_prompt: "请输出详细技术架构设计。".into(),
            ..Default::default()
        };
        let md = serialize_agent_md(&def).expect("serialize");
        let back = parse_agent_md(&md).expect("parse");
        assert_eq!(back.name, "architect");
        assert_eq!(back.description, "设计系统方案");
        assert!(back.spawnable);
        assert!(back.readonly);
        assert_eq!(back.tools, vec!["read", "grep"]);
        assert_eq!(back.max_turns, Some(12));
        assert_eq!(back.memory, vec![MemoryScope::Project]);
        assert!(back.system_prompt.contains("请输出详细技术架构设计"));
    }

    #[test]
    fn safe_md_name_blocks_traversal() {
        assert!(safe_md_name("../evil", "agent").is_err());
        assert!(safe_md_name("a/b", "agent").is_err());
        assert!(safe_md_name("", "agent").is_err());
        assert_eq!(
            safe_md_name("code-reviewer", "agent").unwrap(),
            "code-reviewer"
        );
    }
}
