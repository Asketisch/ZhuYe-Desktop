//! 技能清单扫描、插件技能合入、skills.sh 市场检索与一键安装服务（UI 无关）。

use std::collections::HashSet;

use serde::Serialize;
use zhuye_protocol::Op;
use zhuye_skills::{bundled_skills, scan_skills_dirs};

use crate::error::HostResult;
use crate::state::MinimalAgent;

/// 技能详情 DTO（与核心运行时 catalog 同源）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub path: String,
    pub tools: Vec<String>,
    pub triggers: Vec<String>,
    pub version: Option<String>,
    pub when_paths: Vec<String>,
    pub mcp_collections: Vec<String>,
    pub body: String,
    pub bundled: bool,
    pub plugin_id: Option<String>,
}

/// skills.sh 市场条目。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillMarketEntryInfo {
    pub id: String,
    pub source: String,
    pub slug: String,
    pub official: bool,
}

/// 列出 agent 当前可用的全部技能（工作区 / 用户级 / bundled / 插件合入）。
pub async fn list_skills(agent: &MinimalAgent) -> HostResult<Vec<SkillInfo>> {
    let dirs_owned = zhuye_config::default_skill_dirs(&agent.workspace());
    let dirs: Vec<&std::path::Path> = dirs_owned.iter().map(|p| p.as_path()).collect();
    let scanned = scan_skills_dirs(&dirs);
    let mut seen: HashSet<String> = HashSet::new();
    let mut metas: Vec<_> = scanned
        .into_iter()
        .filter(|m| seen.insert(m.name.clone()))
        .collect();
    let mut bundled: HashSet<String> = HashSet::new();
    if agent.inner.cfg.read().active.bundled_skills {
        for b in bundled_skills() {
            if seen.insert(b.name.clone()) {
                bundled.insert(b.name.clone());
                metas.push(b);
            }
        }
    }
    for (plugin_id, caps) in super::plugins::plugin_capabilities(agent).await {
        for s in &caps.skills {
            if !seen.insert(s.name.clone()) {
                continue;
            }
            let mut meta = zhuye_skills::parse_skill_file(&s.skill_md).unwrap_or_else(|_| {
                zhuye_skills::SkillMeta {
                    name: s.name.clone(),
                    description: s.description.clone().unwrap_or_default(),
                    triggers: Vec::new(),
                    tools: Vec::new(),
                    mcp_collections: Vec::new(),
                    path: s.skill_md.clone(),
                    body: String::new(),
                    version: None,
                    plugin_id: None,
                    when_paths: Vec::new(),
                }
            });
            meta.plugin_id = Some(plugin_id.to_string());
            metas.push(meta);
        }
    }
    Ok(metas
        .into_iter()
        .map(|m| {
            let is_bundled = bundled.contains(&m.name);
            SkillInfo {
                name: m.name,
                description: m.description,
                path: m.path.display().to_string(),
                tools: m.tools,
                triggers: m.triggers,
                version: m.version,
                when_paths: m.when_paths,
                mcp_collections: m.mcp_collections,
                body: m.body,
                bundled: is_bundled,
                plugin_id: m.plugin_id,
            }
        })
        .collect())
}

/// 触发运行时扩展目录重扫。
pub async fn rescan_extensions(
    agent: &MinimalAgent,
    skills: Option<bool>,
    commands: Option<bool>,
) -> HostResult<String> {
    Ok(agent
        .submit_op(Op::RescanExtensions {
            skills: skills.unwrap_or(true),
            commands: commands.unwrap_or(false),
        })
        .await?)
}

/// 查询输入注入防护拦截统计（`Op::QueryGuardStats`）。
pub async fn query_guard_stats(agent: &MinimalAgent) -> HostResult<String> {
    Ok(agent.submit_op(Op::QueryGuardStats).await?)
}

/// 从 GitHub `owner/repo` 或 URL 安装技能并触发重扫。
pub async fn install_skill(agent: &MinimalAgent, repo: &str) -> HostResult<String> {
    zhuye_skills::normalize_repo(repo).map_err(|e| crate::HostError { msg: e.to_string() })?;
    let out_dir = zhuye_config::paths::data_path_or_relative(&["skills"]);
    zhuye_skills::install_from_github(repo, &out_dir)
        .await
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    rescan_extensions(agent, Some(true), Some(false)).await
}

fn market_index_cache_path() -> std::path::PathBuf {
    zhuye_config::paths::data_path_or_relative(&["cache", "skills-market.json"])
}

/// 搜索 skills.sh 目录（复用 24h 本地缓存）。
pub async fn search_skill_market(
    query: &str,
    limit: Option<u32>,
) -> HostResult<Vec<SkillMarketEntryInfo>> {
    let entries = zhuye_skills::fetch_index(&market_index_cache_path(), false)
        .await
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    let hits = zhuye_skills::search_entries(&entries, query, limit.unwrap_or(50) as usize);
    Ok(hits
        .into_iter()
        .map(|h| SkillMarketEntryInfo {
            id: h.id,
            source: h.source,
            slug: h.slug,
            official: h.official,
        })
        .collect())
}

/// 从 skills.sh 安装技能目录到用户级 `~/.zhuye/skills/` 并触发重扫。
pub async fn install_skill_from_market(agent: &MinimalAgent, source: &str) -> HostResult<String> {
    zhuye_skills::normalize_market_source(source)
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    let out_dir = zhuye_config::paths::data_path_or_relative(&["skills"]);
    zhuye_skills::install_skill_from_market(source, &out_dir)
        .await
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    rescan_extensions(agent, Some(true), Some(false)).await
}

/// 强制刷新 skills.sh 目录索引缓存。
pub async fn refresh_skill_market_index() -> HostResult<u32> {
    let entries = zhuye_skills::fetch_index(&market_index_cache_path(), true)
        .await
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    Ok(entries.len() as u32)
}
