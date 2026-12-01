//! Cron 定时调度、Autopilot、多 Agent Discussion 与 DAG Pipeline 编排服务。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::Serialize;
pub use zhuye_app_core::discussion::{
    DiscussionEventSink, DiscussionRunOutcome, DiscussionSessionInfo,
};
pub use zhuye_app_core::pipeline::PipelineConfigSummary;
pub use zhuye_pipeline::PipelineReport;
use zhuye_protocol::{EVENT_ID_NONE, Event, EventMsg, RolloutRecord};
pub use zhuye_stream::autopilot::{AutopilotConfig, AutopilotRun, AutopilotRunStatus};
pub use zhuye_stream::cron::{CronJobSpec, CronSchedule, CronStatus};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 调度器运行时状态摘要。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleStatus {
    pub status: String,
    pub line: String,
    pub total: usize,
    pub enabled: usize,
}

/// 已保存的 DAG Pipeline 配置文件。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineConfigFile {
    pub name: String,
    pub path: String,
    pub toml: String,
}

fn scheduler(agent: &MinimalAgent) -> HostResult<zhuye_stream::cron::CronScheduler> {
    agent.cron_scheduler().ok_or_else(|| HostError {
        msg: "cron scheduler is not ready".into(),
    })
}

/// 列出全部 Cron 定时任务。
pub fn list_schedules(agent: &MinimalAgent) -> HostResult<Vec<CronJobSpec>> {
    Ok(scheduler(agent)?.list())
}

/// 校验并创建一个 Cron 定时任务。
pub fn create_schedule(
    agent: &MinimalAgent,
    schedule: &str,
    prompt: &str,
    name: Option<String>,
) -> HostResult<CronJobSpec> {
    let s = scheduler(agent)?;
    CronSchedule::parse(schedule)?;
    Ok(s.create(schedule, prompt, name)?)
}

/// 更新现有 Cron 定时任务。
pub fn update_schedule(
    agent: &MinimalAgent,
    id: &str,
    schedule: Option<&str>,
    prompt: Option<&str>,
    name: Option<&str>,
    enabled: Option<bool>,
) -> HostResult<CronJobSpec> {
    let s = scheduler(agent)?;
    if s.get(id).is_none() {
        return Err(HostError {
            msg: format!("schedule not found: {id}"),
        });
    }
    if let Some(expr) = schedule {
        CronSchedule::parse(expr)?;
    }
    s.update(id, schedule, prompt, name, enabled)
        .ok_or_else(|| HostError {
            msg: format!("schedule not found: {id}"),
        })
}

/// 删除 Cron 定时任务。
pub fn remove_schedule(agent: &MinimalAgent, id: &str) -> HostResult<bool> {
    Ok(scheduler(agent)?.delete(id))
}

/// 获取调度器汇总状态。
pub fn schedule_status(agent: &MinimalAgent) -> HostResult<ScheduleStatus> {
    let s = scheduler(agent)?;
    let list = s.list();
    let total = list.len();
    let enabled = list.iter().filter(|j| j.enabled).count();
    Ok(ScheduleStatus {
        status: match s.status() {
            CronStatus::Idle => "idle".into(),
            CronStatus::HasJobs => "has_jobs".into(),
        },
        line: s.status_line(),
        total,
        enabled,
    })
}

/// 读取 Autopilot 配置。
pub fn get_autopilot_config(agent: &MinimalAgent) -> HostResult<AutopilotConfig> {
    agent.autopilot_manager().load_config().map_err(Into::into)
}

/// 保存 Autopilot 配置（启用时先校验 5 字段 cron）。
pub fn save_autopilot_config(agent: &MinimalAgent, config: &AutopilotConfig) -> HostResult<()> {
    if config.enabled || !config.schedule.trim().is_empty() {
        CronSchedule::parse(&config.schedule)?;
    }
    agent
        .autopilot_manager()
        .save_config(config)
        .map_err(Into::into)
}

/// 读取 Autopilot 历史运行记录。
pub fn list_autopilot_history(agent: &MinimalAgent) -> HostResult<Vec<AutopilotRun>> {
    agent.autopilot_manager().load_history().map_err(Into::into)
}

/// 清空 Autopilot 历史运行记录。
pub fn clear_autopilot_history(agent: &MinimalAgent) -> HostResult<()> {
    agent
        .autopilot_manager()
        .save_history(&[])
        .map_err(Into::into)
}

/// 列出包含讨论记录的历史会话。
pub fn list_discussions(discussion_id: Option<&str>) -> HostResult<Vec<DiscussionSessionInfo>> {
    Ok(zhuye_app_core::discussion::list_discussions(discussion_id)?)
}

struct DiscussionCancellationGuard {
    agent: MinimalAgent,
    id: u64,
}

impl Drop for DiscussionCancellationGuard {
    fn drop(&mut self) {
        self.agent.remove_discussion_cancellation(self.id);
    }
}

/// 运行一次多 agent 讨论（通过会话通道实时推流 `Collab*` 事件）。
pub async fn run_discussion(
    agent: &MinimalAgent,
    config_path: &Path,
) -> HostResult<DiscussionRunOutcome> {
    let (cancel_id, cancel) = agent.register_discussion_cancellation();
    let _guard = DiscussionCancellationGuard {
        agent: agent.clone(),
        id: cancel_id,
    };
    let tx = agent.session_tx();
    let sink: DiscussionEventSink = Arc::new(move |evt: EventMsg| {
        let _ = tx.send(Event {
            id: EVENT_ID_NONE.to_string(),
            msg: evt,
            seq: 0,
        });
    });
    let recorder = agent.session_recorder();
    if let (Some(recorder), Some(session_id)) = (recorder.clone(), agent.bound_session_id()) {
        let base = zhuye_rollout::path::default_base();
        if zhuye_rollout::index::find_file_by_session_id(&base, &session_id)?.is_none() {
            recorder
                .record(RolloutRecord::SessionMeta {
                    parent_session_id: None,
                    session_id,
                    model: agent.model_spec(),
                    started_at: Utc::now(),
                    workspace: Some(agent.workspace().to_string_lossy().into_owned()),
                })
                .await
                .map_err(|e| HostError { msg: e.to_string() })?;
        }
    }
    Ok(zhuye_app_core::discussion::run_discussion_with_cancel(
        config_path,
        Some(sink),
        recorder,
        cancel,
    )
    .await?)
}

/// 取消进程内仍在运行的多 agent 讨论。
pub fn cancel_discussions(agent: &MinimalAgent) -> usize {
    agent.cancel_discussions()
}

/// 跑已注册 Team 的四阶段预设 Pipeline（plan → prd → exec → verify）。
pub async fn run_team_pipeline(
    agent: &MinimalAgent,
    team_name: &str,
    topic: &str,
) -> HostResult<PipelineReport> {
    Ok(zhuye_app_core::pipeline::run_team_pipeline(agent.task_manager(), team_name, topic).await?)
}

/// 根据 TOML DAG 配置运行流水线。
pub async fn run_pipeline(
    agent: &MinimalAgent,
    config_path: &Path,
    topic: &str,
    failure_policy: Option<&str>,
    inputs: HashMap<String, String>,
) -> HostResult<PipelineReport> {
    Ok(zhuye_app_core::pipeline::run_pipeline_config(
        agent.task_manager(),
        config_path,
        topic,
        failure_policy,
        inputs,
    )
    .await?)
}

/// 实时校验一段 Pipeline TOML 配置。
pub async fn validate_pipeline(
    agent: &MinimalAgent,
    toml_src: &str,
) -> HostResult<PipelineConfigSummary> {
    Ok(zhuye_app_core::pipeline::validate_pipeline_config(agent.task_manager(), toml_src).await?)
}

fn pipelines_dir() -> Option<PathBuf> {
    zhuye_config::paths::data_path(&["pipelines"])
}

/// 列出 `~/.zhuye/pipelines/*.toml` 下的全部流水线配置。
pub fn list_pipeline_configs() -> Vec<PipelineConfigFile> {
    let Some(dir) = pipelines_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<PipelineConfigFile> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                return None;
            }
            let name = path.file_stem()?.to_string_lossy().to_string();
            let toml = std::fs::read_to_string(&path).ok()?;
            Some(PipelineConfigFile {
                name,
                path: path.display().to_string(),
                toml,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 先校验再原子保存 `~/.zhuye/pipelines/<name>.toml`。
pub async fn save_pipeline_config(
    agent: &MinimalAgent,
    name: &str,
    toml_src: &str,
) -> HostResult<PipelineConfigFile> {
    let key = name.trim();
    if key.is_empty() {
        return Err(HostError {
            msg: "pipeline name cannot be empty".into(),
        });
    }
    if key.contains('/') || key.contains('\\') || key.contains('\0') || key == ".." {
        return Err(HostError {
            msg: format!("pipeline name contains invalid characters: {name:?}"),
        });
    }
    let summary = validate_pipeline(agent, toml_src).await?;
    if !summary.valid {
        return Err(HostError {
            msg: format!(
                "invalid pipeline config: {}",
                summary.error.unwrap_or_else(|| "unknown error".into())
            ),
        });
    }
    let dir = pipelines_dir().ok_or_else(|| HostError {
        msg: "no HOME dir for pipelines".into(),
    })?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{key}.toml"));
    crate::persistence::write_atomic(&path, toml_src.as_bytes())?;
    Ok(PipelineConfigFile {
        name: key.to_string(),
        path: path.display().to_string(),
        toml: toml_src.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zhuye_protocol::ThreadId;
    use zhuye_stream::cron::CronScheduler;

    #[test]
    fn cron_schedule_parse_and_job_round_trip() {
        let sched = CronScheduler::new(None, ThreadId::new());
        let job = sched
            .create("*/15 * * * *", "检查依赖更新", Some("dep-check".into()))
            .expect("create");
        assert!(job.enabled);
        assert_eq!(sched.list().len(), 1);
        assert!(CronSchedule::parse("bad").is_err());
    }
}
