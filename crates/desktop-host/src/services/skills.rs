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

/// 隔离区 `.zhuye/skills-candidates/` 中待审/已审候选技能摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCandidateInfo {
    pub name: String,
    pub description: String,
    pub source: String,
    pub session_id: Option<String>,
    pub created_at: String,
    pub status: String,
    pub scan_blocked: bool,
    pub scan_summary: String,
    pub reason: Option<String>,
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

/// 从 GitHub `owner/repo` 或 URL 安装技能并触发重扫（默认消费全局 `gh-proxy.com` 加速策略）。
pub async fn install_skill(agent: &MinimalAgent, repo: &str) -> HostResult<String> {
    let accel = crate::services::download::global_accel_options();
    install_skill_with_accel(agent, repo, &accel).await
}

/// 从 GitHub `owner/repo` 或 URL 加速安装技能并触发重扫。
pub async fn install_skill_with_accel(
    agent: &MinimalAgent,
    repo: &str,
    accel: &crate::domain::download_mirrors::DownloadAccelerationOptions,
) -> HostResult<String> {
    let out_dir = zhuye_config::paths::data_path_or_relative(&["skills"]);
    crate::services::skills_accel::install_github_skill_accel(repo, &out_dir, accel).await?;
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

/// 从 skills.sh 安装技能目录到用户级 `~/.zhuye/skills/` 并触发重扫（默认消费全局 `gh-proxy.com` 加速策略）。
pub async fn install_skill_from_market(agent: &MinimalAgent, source: &str) -> HostResult<String> {
    let accel = crate::services::download::global_accel_options();
    install_skill_from_market_with_accel(agent, source, &accel).await
}

/// 从 skills.sh 加速拉取技能目录到用户级 `~/.zhuye/skills/` 并触发重扫。
pub async fn install_skill_from_market_with_accel(
    agent: &MinimalAgent,
    source: &str,
    accel: &crate::domain::download_mirrors::DownloadAccelerationOptions,
) -> HostResult<String> {
    let out_dir = zhuye_config::paths::data_path_or_relative(&["skills"]);
    crate::services::skills_accel::install_market_skill_accel(source, &out_dir, accel).await?;
    rescan_extensions(agent, Some(true), Some(false)).await
}

/// 强制刷新 skills.sh 目录索引缓存。
pub async fn refresh_skill_market_index() -> HostResult<u32> {
    let entries = zhuye_skills::fetch_index(&market_index_cache_path(), true)
        .await
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    Ok(entries.len() as u32)
}

fn candidate_dirs(
    agent: &MinimalAgent,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let root = agent.workspace().join(".zhuye");
    (
        root.join("skills-candidates"),
        root.join("skills"),
        root.join("skills-lock.json"),
    )
}

fn to_candidate_info(rec: zhuye_skills::candidates::SkillCandidateRecord) -> SkillCandidateInfo {
    use zhuye_skills::candidates::SkillCandidateStatus;
    let status = match rec.meta.status {
        SkillCandidateStatus::Pending => "pending",
        SkillCandidateStatus::Approved => "approved",
        SkillCandidateStatus::Rejected => "rejected",
    }
    .to_string();
    let scan_blocked = rec.meta.scan_report.is_blocked();
    let scan_summary = rec.meta.scan_report.summary();
    SkillCandidateInfo {
        name: rec.meta.name,
        description: rec.description,
        source: rec.meta.source,
        session_id: rec.meta.session_id,
        created_at: rec.meta.created_at,
        status,
        scan_blocked,
        scan_summary,
        reason: rec.meta.reason,
    }
}

/// 列出当前工作区 `.zhuye/skills-candidates/` 隔离区内的候选技能及安全扫描摘要。
pub fn list_skill_candidates(agent: &MinimalAgent) -> HostResult<Vec<SkillCandidateInfo>> {
    let (cand_dir, _, _) = candidate_dirs(agent);
    let list = zhuye_skills::candidates::list_candidates(&cand_dir)
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    Ok(list.into_iter().map(to_candidate_info).collect())
}

/// 审核批准候选技能：原子晋升至 `.zhuye/skills/`、写入锁定清单并重扫技能目录，返回安装路径。
pub async fn promote_skill_candidate(agent: &MinimalAgent, name: &str) -> HostResult<String> {
    let (cand_dir, active_dir, lock_path) = candidate_dirs(agent);
    let installed_dir =
        zhuye_skills::candidates::promote_candidate(&cand_dir, &active_dir, name, Some(&lock_path))
            .map_err(|e| crate::HostError { msg: e.to_string() })?;
    if let Err(error) = rescan_extensions(agent, Some(true), Some(false)).await {
        tracing::warn!(skill = %name, %error, "提升候选技能后重扫扩展失败");
    }
    Ok(installed_dir.display().to_string())
}

/// 拒绝候选技能并保留审计理由。
pub fn reject_skill_candidate(
    agent: &MinimalAgent,
    name: &str,
    reason: Option<&str>,
) -> HostResult<SkillCandidateInfo> {
    let (cand_dir, _, _) = candidate_dirs(agent);
    let rec = zhuye_skills::candidates::reject_candidate(&cand_dir, name, reason)
        .map_err(|e| crate::HostError { msg: e.to_string() })?;
    Ok(to_candidate_info(rec))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_candidate(agent: &MinimalAgent, name: &str, body: &str) {
        let dir = agent
            .workspace()
            .join(".zhuye")
            .join("skills-candidates")
            .join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = format!("---\nname: {name}\ndescription: test candidate\n---\n{body}\n");
        std::fs::write(dir.join("SKILL.md"), raw).unwrap();
    }

    #[tokio::test]
    async fn skill_candidates_list_promote_and_reject_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let agent = MinimalAgent::new_empty_isolated();
        agent.set_workspace(dir.path().to_path_buf());
        seed_candidate(&agent, "cand-ok", "安全技能说明");
        seed_candidate(&agent, "cand-drop", "待拒绝技能");

        let listed = list_skill_candidates(&agent).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().all(|c| c.status == "pending"));

        let promoted_path = promote_skill_candidate(&agent, "cand-ok").await.unwrap();
        assert!(
            std::path::Path::new(&promoted_path)
                .join("SKILL.md")
                .exists()
        );
        assert!(
            agent.workspace().join(".zhuye/skills-lock.json").exists(),
            "晋升应写入 skills-lock.json 锁定清单"
        );

        let rejected = reject_skill_candidate(&agent, "cand-drop", Some("无需保留")).unwrap();
        assert_eq!(rejected.status, "rejected");
        assert_eq!(rejected.reason.as_deref(), Some("无需保留"));
    }
}
